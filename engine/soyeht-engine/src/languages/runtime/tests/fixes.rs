//! Regression tests for document close/reopen, symlink URIs, transient errors, and timeouts.

use super::pending::{core_with_a_ready_server_and_no_link, edit, waiting, written};
use super::*;
use crate::languages::state::{Query, REQUEST_TIMEOUT_MS};
use soyeht_lsp::RequestKind;
use soyeht_protocol::LspState;

#[test]
fn closing_a_file_sends_did_close_and_reopening_sends_did_open_with_non_decreasing_version() {
    let (mut core, _directory, key) = core_with_a_ready_server_and_no_link();
    // Another file keeps the server needed.
    open_rust_file(&mut core, "f0");
    let mut first = open_rust_file(&mut core, "f1");
    first.relative_path = "shared.rs".into();
    first.pane_id = Some("left".into());
    core.editor.insert(first.clone());
    core.sync_language_document(&key, &first).unwrap();
    edit(&mut core, &key, &mut first, "edited");
    language_mut(&mut core.languages, &key)
        .unwrap()
        .diagnostics
        .insert("f1".into(), Vec::new());

    // Closing the pane removes the file, sends didClose, and forgets document + diagnostics.
    core.editor.remove_pane("left");
    parking::files_left(&mut core, &["f1".into()]);
    let server = language(&core.languages, &key).unwrap();
    assert!(server.documents.is_empty());
    assert!(server.diagnostics.is_empty());

    // Reopening the same path with a new file_id and revision 1 sends didOpen (not didChange).
    let mut reopened = open_rust_file(&mut core, "f2");
    reopened.relative_path = "shared.rs".into();
    reopened.disk_text = "fresh\n".into();
    core.editor.insert(reopened.clone());
    core.sync_language_document(&key, &reopened).unwrap();
    assert_eq!(
        waiting(&core, &key),
        [
            written("didOpen", "shared.rs", "fn main() {}\n"),
            written("didChange", "shared.rs", "edited"),
            written("didClose", "shared.rs", ""),
            written("didOpen", "shared.rs", "fresh\n"),
        ]
    );
    assert_eq!(
        language(&core.languages, &key)
            .unwrap()
            .documents
            .values()
            .next()
            .unwrap()
            .file_id,
        "f2"
    );
}

#[test]
fn the_last_file_closed_is_closed_in_the_server_only_when_it_is_opened_again() {
    let (mut core, _directory, key) = core_with_a_ready_server_and_no_link();
    let mut file = open_rust_file(&mut core, "main");
    core.sync_language_document(&key, &file).unwrap();
    core.editor.remove_pane("agent");
    parking::files_left(&mut core, &["main".into()]);
    let opened = written("didOpen", "main.rs", "fn main() {}\n");
    assert_eq!(waiting(&core, &key), std::slice::from_ref(&opened));

    file.file_id = "again".into();
    core.sync_language_document(&key, &file).unwrap();
    let closed = written("didClose", "main.rs", "");
    assert_eq!(waiting(&core, &key), [opened.clone(), closed, opened]);
}

#[cfg(unix)]
#[test]
fn symlinked_workspace_uses_canonical_uri_for_queries_and_formatting() {
    let (core, directory) = core_with_agent(&[]);
    let link = directory
        .parent()
        .unwrap()
        .join(format!("soyeht-ws-link-{}", Uuid::new_v4().simple()));
    std::os::unix::fs::symlink(&directory, &link).unwrap();
    let mut workspace = crate::model::workspace(&core.store, "workspace").unwrap();
    workspace.path = link.to_string_lossy().into_owned();

    let canonical_root = crate::project_trust::root_of(&workspace.path);
    let expected = file_uri(Path::new(&canonical_root), "src/lib.rs").unwrap();
    assert_eq!(
        workspace_file_uri(&workspace, "src/lib.rs").unwrap(),
        expected
    );
    let _ = std::fs::remove_file(&link);
}

#[test]
fn transient_lsp_errors_are_not_cached_while_permanent_refusals_are() {
    let (mut core, _directory, key) = core_with_a_ready_server_and_no_link();
    let uri = "file:///workspace/main.rs";
    let queue_symbols = |core: &mut Core, context: &str| {
        let query = Query {
            kind: RequestKind::Symbols,
            file_id: "f1".into(),
            revision: 1,
            uri: uri.into(),
            position: None,
            mutation: None,
        };
        language_mut(&mut core.languages, &key)
            .unwrap()
            .queue(context, query)
            .unwrap()
            .unwrap()["id"]
            .as_u64()
            .unwrap()
    };

    // Transient error (-32801 ContentModified): delivered then removed so retry re-queries.
    let id = queue_symbols(&mut core, "symbols:f1:1");
    let transient = soyeht_lsp::encode(&json!({
        "jsonrpc": "2.0", "id": id,
        "error": {"code": -32801, "message": "indexing"}
    }))
    .unwrap();
    language_mut(&mut core.languages, &key)
        .unwrap()
        .accept(&transient)
        .unwrap();
    core.publish_language_completions(&key).unwrap();
    assert!(
        core.language_result(&key, "symbols:f1:1")
            .unwrap()
            .is_none()
    );

    // Permanent refusal (-32601 MethodNotFound): kept for the same text.
    let id = queue_symbols(&mut core, "symbols:f1:1");
    let permanent = soyeht_lsp::encode(&json!({
        "jsonrpc": "2.0", "id": id,
        "error": {"code": -32601, "message": "method not found"}
    }))
    .unwrap();
    language_mut(&mut core.languages, &key)
        .unwrap()
        .accept(&permanent)
        .unwrap();
    core.publish_language_completions(&key).unwrap();
    assert!(core.language_result(&key, "symbols:f1:1").is_err());
}

#[test]
fn unanswered_requests_time_out_and_trust_revocation_fails_waiters() {
    let (mut core, _directory, key) = core_with_a_ready_server_and_no_link();
    core.watch.pretend_active();

    // 1. Timeout via the tick frees the slot, drops the waiter, and drops late answers.
    with_a_request_for_symbols(&mut core, &key);
    let now = core.now_ms();
    language_mut(&mut core.languages, &key)
        .unwrap()
        .note_request_sent("symbols:closed:1", now);
    core.add_language_waiter("symbols:closed:1", "c1", json!(1), "file.symbols")
        .unwrap();
    assert_eq!(
        next_due(&core),
        Some(std::time::Duration::from_millis(REQUEST_TIMEOUT_MS as u64))
    );

    core.clock = Arc::new(crate::ports::testing::FixedClock(now + REQUEST_TIMEOUT_MS));
    core.advance_language_servers();

    assert!(!core.language_waiters.contains_key("symbols:closed:1"));
    let server = language_mut(&mut core.languages, &key).unwrap();
    assert_eq!(server.client.pending(), 0);
    assert!(!server.has_pending_work());
    // A late answer to the given-up request is dropped.
    let late = soyeht_lsp::encode(&json!({"jsonrpc": "2.0", "id": 1, "result": []})).unwrap();
    server.accept(&late).unwrap();
    assert!(server.completed("symbols:closed:1").is_none());

    // 2. Revoking trust fails in-flight waiters immediately.
    let server = language_mut(&mut core.languages, &key).unwrap();
    server.trusted = true;
    server.trust_recorded = true;
    with_a_request_for_symbols(&mut core, &key);
    core.add_language_waiter("symbols:closed:1", "c1", json!(2), "file.symbols")
        .unwrap();
    assert!(core.follow_language_trust(&key, None).unwrap());
    assert!(!core.language_waiters.contains_key("symbols:closed:1"));
    let server = language(&core.languages, &key).unwrap();
    assert!(!server.has_pending_work());
    assert_eq!(server.state, LspState::Restricted);
}
