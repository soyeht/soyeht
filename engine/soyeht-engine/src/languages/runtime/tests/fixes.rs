//! Regression tests for document close/reopen, symlink URIs, transient errors, and timeouts.

use super::pending::{core_with_a_ready_server_and_no_link, edit, stored, waiting, written};
use super::*;
use crate::languages::state::{Query, REQUEST_TIMEOUT_MS};
use soyeht_lsp::RequestKind;
use soyeht_protocol::LspState;
use soyeht_store::test_support::commits_made_here;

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

/// Asks `query` of the server and gives the id of the request.
fn queued(core: &mut Core, key: &str, context: &str, query: Query) -> u64 {
    let server = language_mut(&mut core.languages, key).unwrap();
    let request = server.queue(context, query).unwrap().unwrap();
    request["id"].as_u64().unwrap()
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
        queued(core, &key, context, query)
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

#[test]
fn diagnostics_are_forgotten_when_the_last_file_closes_and_when_a_server_restarts() {
    let (mut core, directory, key) = core_with_a_ready_server_and_no_link();
    let mut file = open_rust_file(&mut core, "first");
    core.sync_language_document(&key, &file).unwrap();
    let uri = file_uri(&directory, &file.relative_path).unwrap();
    let place = json!({"line":0,"character":0});
    let published = soyeht_lsp::encode(&json!({
        "jsonrpc": "2.0",
        "method": "textDocument/publishDiagnostics",
        "params": {
            "uri": uri,
            "diagnostics": [{"range":{"start":place,"end":place},"message":"err"}]
        }
    }))
    .unwrap();
    let server = language_mut(&mut core.languages, &key).unwrap();
    server.accept(&published).unwrap();
    server.lost_diagnostics.insert("first".into(), (1, 0));
    core.persist_language_server(&key, Vec::new()).unwrap();

    // Closing the only open file forgets its diagnostics in memory and in the store.
    core.editor.remove_pane("agent");
    parking::files_left(&mut core, &["first".into()]);
    let server = language(&core.languages, &key).unwrap();
    assert!(server.diagnostics.is_empty() && server.lost_diagnostics.is_empty());
    assert!(stored(&core).get(&key).unwrap().diagnostics.is_empty());

    // Reopening the file shows its diagnostics when the server publishes them again.
    file.file_id = "second".into();
    core.editor.insert(file.clone());
    core.sync_language_document(&key, &file).unwrap();
    let server = language_mut(&mut core.languages, &key).unwrap();
    server.accept(&published).unwrap();
    assert_eq!(server.diagnostics["second"].len(), 1);

    // Starting a new process drops diagnostics of files that are not open.
    server.diagnostics.insert("stale".into(), Vec::new());
    server.lost_diagnostics.insert("stale".into(), (1, 0));
    core.activate_language_server(&key).unwrap();
    let server = language(&core.languages, &key).unwrap();
    assert!(!server.diagnostics.contains_key("stale"));
    assert!(!server.lost_diagnostics.contains_key("stale"));
    assert!(server.diagnostics.contains_key("second"));
    assert!(
        !stored(&core)
            .get(&key)
            .unwrap()
            .diagnostics
            .contains_key("stale")
    );
}

#[test]
fn adopting_an_uninitialized_process_on_reconnect_sends_initialize_and_sets_deadline() {
    let (mut core, directory, key) = core_with_a_pending_write();
    trust(&mut core, &directory);
    core.lose_supervisor_link();
    open_rust_file(&mut core, "open");
    let server = language_mut(&mut core.languages, &key).unwrap();
    server.trust_recorded = true;
    server.pending_writes.clear();
    let mut held = language_process(&core, &key, "language-process");
    held.spawn = core.language_launch(&key).unwrap().spawn;

    // Fresh adoption persists once, with both instance and initialize together.
    let before = commits_made_here();
    core.adopt_language_process(&key, &held).unwrap();
    assert_eq!(commits_made_here() - before, 1);

    // Reconnecting to a checkpoint with an adopted process but no initialize sends it.
    let server = language_mut(&mut core.languages, &key).unwrap();
    server.client = soyeht_lsp::Client::default();
    server.pending_writes.clear();
    server.request_sent_ms.clear();
    core.persist_language_server(&key, Vec::new()).unwrap();
    core.languages = stored(&core);

    core.reconcile_language_servers(&[held]).unwrap();

    let server = language(&core.languages, &key).unwrap();
    assert!(server.client.has_context("initialize"));
    assert!(server.next_request_timeout_ms().is_some());
    assert_eq!(server.pending_writes.len(), 1);
    assert!(
        stored(&core)
            .get(&key)
            .unwrap()
            .client
            .has_context("initialize")
    );
}

#[test]
fn failed_format_is_not_reapplied_on_later_completion() {
    let (mut core, _directory, key) = core_with_a_ready_server_and_no_link();
    let (conn, _rx) = crate::test_panes::handshaken_connection(&mut core);
    let intent = crate::languages::state::MutationIntent {
        scope: "s".into(),
        key: "k1".into(),
        fingerprint: "fp1".into(),
        author: core.file_author(&conn).unwrap(),
    };
    let context = "format:fmt:1:abc";
    let query = Query {
        kind: RequestKind::Formatting,
        file_id: "fmt".into(),
        revision: 1,
        uri: "file:///workspace/fmt.rs".into(),
        position: None,
        mutation: Some(intent),
    };
    let id = queued(&mut core, &key, context, query);
    let start = json!({"line": 0, "character": 0});
    let end = json!({"line": 1, "character": 0});
    let reply = soyeht_lsp::encode(&json!({
        "jsonrpc": "2.0",
        "id": id,
        "result": [{"range": {"start": start, "end": end}, "newText": "fn main() { /* fmt */ }\n"}]
    }))
    .unwrap();
    language_mut(&mut core.languages, &key)
        .unwrap()
        .accept(&reply)
        .unwrap();

    // First publish fails to apply (file missing from editor); entry must not linger.
    core.publish_language_completions(&key).unwrap();
    assert!(
        language(&core.languages, &key)
            .unwrap()
            .completed(context)
            .is_none()
    );

    // Later unrelated publish must not silently apply the previously failed format.
    open_rust_file(&mut core, "fmt");
    core.publish_language_completions(&key).unwrap();
    assert_eq!(core.editor.stored("fmt").unwrap().revision, 1);
    assert_eq!(
        core.editor.stored("fmt").unwrap().disk_text,
        "fn main() {}\n"
    );
}

#[test]
fn retrying_file_format_with_same_idempotency_key_returns_receipt() {
    let (mut core, directory, key) = core_with_a_pending_write();
    trust(&mut core, &directory);
    link_counting_spawns(&mut core, Vec::new(), false);
    let server = language_mut(&mut core.languages, &key).unwrap();
    server.pending_writes.clear();
    server.state = LspState::Ready;
    server.trust_recorded = true;
    let (conn, _rx) = crate::test_panes::handshaken_connection(&mut core);
    open_rust_file(&mut core, "fmt");
    let params = json!({"fileId": "fmt", "baseRevision": "1", "idempotencyKey": "k-fmt"});
    assert!(matches!(
        core.language_format(&conn, json!(1), &params).unwrap(),
        crate::dispatch::Outcome::Queued
    ));
    let zero = json!({"line": 0, "character": 0});
    let next = json!({"line": 1, "character": 0});
    let reply = soyeht_lsp::encode(&json!({
        "jsonrpc": "2.0",
        "id": 1,
        "result": [{"range": {"start": zero, "end": next}, "newText": "fn main() { /* ok */ }\n"}]
    }))
    .unwrap();
    language_mut(&mut core.languages, &key)
        .unwrap()
        .accept(&reply)
        .unwrap();
    core.publish_language_completions(&key).unwrap();
    assert_eq!(core.editor.stored("fmt").unwrap().revision, 2);

    let replayed = core.language_format(&conn, json!(2), &params).unwrap();
    let crate::dispatch::Outcome::Reply(result) = replayed else {
        panic!("expected replayed reply");
    };
    assert_eq!(result["file"]["revision"], "2");

    let conflict = json!({"fileId": "fmt", "baseRevision": "2", "idempotencyKey": "k-fmt"});
    assert!(matches!(
        core.language_format(&conn, json!(3), &conflict),
        Err(errors::Error::IdempotencyConflict(_))
    ));
}

#[test]
fn opening_another_file_during_idle_grace_closes_the_last_closed_document() {
    let (mut core, directory, key) = core_with_a_ready_server_and_no_link();
    let first = open_rust_file(&mut core, "first");
    core.sync_language_document(&key, &first).unwrap();
    language_mut(&mut core.languages, &key)
        .unwrap()
        .pending_writes
        .clear();
    core.editor.remove_pane("agent");
    parking::files_left(&mut core, &["first".into()]);
    assert!(
        language(&core.languages, &key)
            .unwrap()
            .idle_since_ms
            .is_some()
    );

    let second = open_rust_file(&mut core, "second");
    core.sync_language_document(&key, &second).unwrap();

    assert_eq!(
        waiting(&core, &key),
        [
            written("didClose", "first.rs", ""),
            written("didOpen", "second.rs", "fn main() {}\n"),
        ]
    );
    let server = language_mut(&mut core.languages, &key).unwrap();
    assert_eq!(server.documents.len(), 1);
    assert_eq!(server.documents.values().next().unwrap().file_id, "second");

    let stale_uri = file_uri(&directory, &first.relative_path).unwrap();
    let diag = published_diagnostic(&stale_uri, "old");
    server.accept(&diag).unwrap();
    assert!(server.diagnostics.is_empty());
}

fn published_diagnostic(uri: &str, message: &str) -> Vec<u8> {
    let pos = json!({"line": 0, "character": 0});
    let item = json!({"range": {"start": pos, "end": pos}, "message": message});
    soyeht_lsp::encode(&json!({
        "jsonrpc": "2.0",
        "method": "textDocument/publishDiagnostics",
        "params": {"uri": uri, "diagnostics": [item]}
    }))
    .unwrap()
}

#[test]
fn late_diagnostics_during_idle_grace_are_ignored_for_closed_files() {
    let (mut core, directory, key) = core_with_a_ready_server_and_no_link();
    let file = open_rust_file(&mut core, "only");
    core.sync_language_document(&key, &file).unwrap();
    language_mut(&mut core.languages, &key)
        .unwrap()
        .pending_writes
        .clear();

    core.editor.remove_pane("agent");
    parking::files_left(&mut core, &["only".into()]);
    assert!(
        language(&core.languages, &key)
            .unwrap()
            .idle_since_ms
            .is_some()
    );

    let uri = file_uri(&directory, &file.relative_path).unwrap();
    link_counting_spawns(&mut core, published_diagnostic(&uri, "late"), false);
    core.advance_language_servers();
    core.advance_language_servers();

    assert!(
        language(&core.languages, &key)
            .unwrap()
            .diagnostics
            .is_empty()
    );
    assert!(stored(&core).get(&key).unwrap().diagnostics.is_empty());
    pass_the_grace(&mut core);
    assert!(stored(&core).get(&key).unwrap().diagnostics.is_empty());
}

#[test]
fn closing_one_of_two_panes_on_same_file_rebinds_document_to_open_pane() {
    let (mut core, directory, key) = core_with_a_ready_server_and_no_link();
    let mut first = open_rust_file(&mut core, "f1");
    first.relative_path = "shared.rs".into();
    first.pane_id = Some("left".into());
    core.editor.insert(first.clone());
    core.sync_language_document(&key, &first).unwrap();

    let mut second = open_rust_file(&mut core, "f2");
    second.relative_path = "shared.rs".into();
    core.editor.insert(second);

    core.editor.remove_pane("left");
    parking::files_left(&mut core, &["f1".into()]);

    let uri = file_uri(&directory, "shared.rs").unwrap();
    assert_eq!(
        language(&core.languages, &key).unwrap().documents[&uri].file_id,
        "f2"
    );
    assert_eq!(
        stored(&core).get(&key).unwrap().documents[&uri].file_id,
        "f2"
    );

    // Syncing another file does not close shared.rs while f2 is still open.
    language_mut(&mut core.languages, &key)
        .unwrap()
        .pending_writes
        .clear();
    let other = open_rust_file(&mut core, "other");
    core.sync_language_document(&key, &other).unwrap();
    assert!(
        !waiting(&core, &key)
            .iter()
            .any(|(method, doc, _)| method == "didClose" && doc == "shared.rs")
    );
    assert!(
        language(&core.languages, &key)
            .unwrap()
            .documents
            .contains_key(&uri)
    );

    // Late diagnostics route to the still-open pane's file_id.
    language_mut(&mut core.languages, &key)
        .unwrap()
        .pending_writes
        .clear();
    link_counting_spawns(&mut core, published_diagnostic(&uri, "still-open"), false);
    core.advance_language_servers();
    core.advance_language_servers();
    assert_eq!(
        language(&core.languages, &key).unwrap().diagnostics["f2"][0].message,
        "still-open"
    );
}
