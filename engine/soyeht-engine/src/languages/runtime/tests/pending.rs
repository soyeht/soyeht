//! What waits for the supervisor while there is no link stays bounded: one change for each
//! document, under a limit for the server.

use super::*;
use crate::languages::state::PENDING_WRITE_BYTES;
use soyeht_protocol::LspState;
use soyeht_store::test_support::commits_made_here;

/// A running server, ready, whose supervisor link is gone.
pub(super) fn core_with_a_ready_server_and_no_link() -> (Core, std::path::PathBuf, String) {
    let (mut core, directory, key) = core_with_a_pending_write();
    let server = language_mut(&mut core.languages, &key).unwrap();
    server.pending_writes.clear();
    server.state = LspState::Ready;
    core.lose_supervisor_link();
    (core, directory, key)
}

/// Gives `file` the text `text` in a new revision, and tells the server.
pub(super) fn edit(core: &mut Core, key: &str, file: &mut EditorFile, text: &str) {
    file.revision += 1;
    file.draft_text = Some(text.into());
    core.editor.insert(file.clone());
    core.sync_language_document(key, file).unwrap();
}

/// The method, document and text (empty when it has none) of a frame written to a server.
pub(super) fn read_frame(frame: &[u8]) -> (String, String, String) {
    let frame = std::str::from_utf8(frame).unwrap();
    let (_, body) = frame.split_once("\r\n\r\n").unwrap();
    let message: Value = serde_json::from_str(body).unwrap();
    let document = &message["params"]["textDocument"];
    let text = document["text"]
        .as_str()
        .or_else(|| message["params"]["contentChanges"][0]["text"].as_str());
    (
        message["method"]
            .as_str()
            .unwrap()
            .replace("textDocument/", ""),
        document["uri"]
            .as_str()
            .unwrap()
            .rsplit('/')
            .next()
            .unwrap()
            .into(),
        text.unwrap_or_default().into(),
    )
}

pub(super) fn waiting(core: &Core, key: &str) -> Vec<(String, String, String)> {
    let server = language(&core.languages, key).unwrap();
    server
        .pending_writes
        .values()
        .map(|bytes| read_frame(&STANDARD.decode(bytes).unwrap()))
        .collect()
}

pub(super) fn written(method: &str, document: &str, text: &str) -> (String, String, String) {
    (method.into(), document.into(), text.into())
}

#[test]
fn with_no_link_one_change_of_each_document_waits_and_the_next_link_gets_it_once() {
    let (mut core, _directory, key) = core_with_a_ready_server_and_no_link();
    let mut first = open_rust_file(&mut core, "first");
    core.sync_language_document(&key, &first).unwrap();
    edit(&mut core, &key, &mut first, "first, once");
    let mut second = open_rust_file(&mut core, "second");
    core.sync_language_document(&key, &second).unwrap();
    for number in 0..20 {
        edit(&mut core, &key, &mut first, &format!("first {number}"));
    }
    edit(&mut core, &key, &mut second, "second, once");
    edit(&mut core, &key, &mut first, "first, last");

    // Each document is opened before it is changed, and the changes go in the order of the
    // last edits.
    let expected = [
        written("didOpen", "first.rs", "fn main() {}\n"),
        written("didOpen", "second.rs", "fn main() {}\n"),
        written("didChange", "second.rs", "second, once"),
        written("didChange", "first.rs", "first, last"),
    ];
    assert_eq!(waiting(&core, &key), expected);

    core.background = crate::offload::Background::default();
    let sent = Arc::new(std::sync::Mutex::new(Vec::new()));
    let record = Arc::clone(&sent);
    link_answering(&mut core, move |request, _| match request {
        Request::Input { bytes, .. } => {
            let frame = STANDARD.decode(bytes).unwrap();
            record.lock().unwrap().push(read_frame(&frame));
            Response::Accepted { bytes: frame.len() }
        }
        Request::Drain { from_seq, .. } => quiet_read(from_seq),
        _ => Response::Ok,
    });
    for _ in 0..3 {
        core.advance_language_servers();
        apply_until_idle(&mut core);
    }
    assert_eq!(*sent.lock().unwrap(), expected);
    assert!(waiting(&core, &key).is_empty());
}

#[test]
fn typing_in_a_large_document_with_no_link_stays_within_what_the_store_takes() {
    let (mut core, _directory, key) = core_with_a_ready_server_and_no_link();
    let mut file = open_rust_file(&mut core, "large");
    core.sync_language_document(&key, &file).unwrap();
    let text = "x".repeat(100 * 1024);

    for _ in 0..50 {
        edit(&mut core, &key, &mut file, &text);
    }

    let server = language(&core.languages, &key).unwrap();
    assert_eq!(server.pending_writes.len(), 2);
    assert_eq!(
        (server.state.clone(), server.generation),
        (LspState::Ready, 1)
    );
}

/// The servers as the store has them, which is what an engine that starts again reads.
pub(super) fn stored(core: &Core) -> crate::languages::Service {
    crate::languages::Service::restore(core.store.language_server_checkpoints().unwrap()).unwrap()
}

#[test]
fn a_server_that_is_not_ready_is_stored_once_and_told_the_last_text_when_it_is() {
    let (mut core, directory) = core_with_agent(&[]);
    trust(&mut core, &directory);
    core.lose_supervisor_link();
    let mut file = open_rust_file(&mut core, "open");
    let key = crate::languages::Service::key(&file.workspace_id, &file.language).unwrap();
    core.track_language_file(&file);

    let before = commits_made_here();
    for number in 0..20 {
        edit(&mut core, &key, &mut file, &format!("text {number}"));
    }
    assert_eq!(commits_made_here(), before);

    // An engine that starts again still knows the file is open, and opens it with its last text.
    core.languages = stored(&core);
    let server = language_mut(&mut core.languages, &key).unwrap();
    assert_eq!(server.documents.len(), 1);
    server.state = LspState::Ready;
    core.sync_language_document(&key, &file).unwrap();
    assert_eq!(
        waiting(&core, &key),
        [written("didOpen", "open.rs", "text 19")]
    );
}

#[test]
fn what_an_edit_makes_a_stopped_server_forget_is_stored_and_once() {
    let (mut core, _directory, key) = core_with_a_ready_server_and_no_link();
    let mut file = open_rust_file(&mut core, "open");
    core.sync_language_document(&key, &file).unwrap();
    let server = language_mut(&mut core.languages, &key).unwrap();
    server.restart("stopped").unwrap();
    server.diagnostics.insert("open".into(), Vec::new());
    core.persist_language_server(&key, Vec::new()).unwrap();

    let before = commits_made_here();
    for text in ["once", "twice", "again"] {
        edit(&mut core, &key, &mut file, text);
    }
    assert_eq!(commits_made_here() - before, 1);
    assert!(stored(&core).get(&key).unwrap().diagnostics.is_empty());
}

#[tokio::test]
async fn renaming_same_language_file_while_in_use_closes_old_lsp_document_and_fails_waiters() {
    let mut fixture =
        crate::editor::test_fixture::EditorFixture::new(&[("main.rs", "fn main() {}\n")]).await;
    let file_id = fixture.open("main.rs", false)["file"]["fileId"]
        .as_str()
        .unwrap()
        .to_owned();
    let root = crate::project_trust::root_of(&fixture.project().to_string_lossy());
    let mut server = Server::new(&fixture.workspace_id, &root, EditorLanguage::Rust)
        .unwrap()
        .with_trust(false);
    let (old_uri, new_uri) = (
        file_uri(Path::new(&root), "main.rs").unwrap(),
        file_uri(Path::new(&root), "moved.rs").unwrap(),
    );
    server.state = LspState::Ready;
    server.instance_id = Some("lsp-1".into());
    server.documents.insert(
        old_uri.clone(),
        crate::languages::state::OpenDocument {
            file_id: file_id.clone(),
            revision: 1,
            generation: server.generation,
        },
    );
    server.requests.insert(
        "ctx-1".into(),
        crate::languages::state::Query {
            kind: soyeht_lsp::RequestKind::Symbols,
            file_id,
            revision: 1,
            uri: old_uri.clone(),
            position: None,
            mutation: None,
        },
    );
    let key_id = fixture.core.languages.insert(server).unwrap();
    let waiter = crate::model::Waiter {
        connection: fixture.connection.clone(),
        request_id: json!(501),
        method: "file.symbols".into(),
    };
    fixture
        .core
        .language_waiters
        .insert("ctx-1".into(), vec![waiter]);
    let ws = fixture.workspace_id.clone();
    let params = json!({"workspaceId":ws,"from":"main.rs","to":"moved.rs","idempotencyKey":"r1"});
    fixture.call("project.entry.rename", params);
    let server = fixture.core.languages.get(&key_id).unwrap();
    assert!(!server.documents.contains_key(&old_uri) && server.documents.contains_key(&new_uri));
    assert!(server.requests.is_empty() && fixture.core.language_waiters.is_empty());
    assert!(
        waiting(&fixture.core, &key_id)
            .iter()
            .any(|(m, d, _)| m == "didClose" && d == "main.rs")
    );
}

#[test]
fn writes_past_the_limit_with_no_link_are_dropped_and_the_next_link_starts_the_server_again() {
    let (mut core, directory, key) = core_with_a_ready_server_and_no_link();
    // A folder nobody trusts starts no Rust server at all.
    trust(&mut core, &directory);
    language_mut(&mut core.languages, &key)
        .unwrap()
        .pending_writes
        .insert("bulk".into(), "A".repeat(PENDING_WRITE_BYTES));
    let mut file = open_rust_file(&mut core, "open");

    core.sync_language_document(&key, &file).unwrap();

    let server = language(&core.languages, &key).unwrap();
    assert!(server.pending_writes.is_empty());
    assert_eq!(
        (server.state.clone(), server.generation),
        (LspState::Restarting, 2)
    );
    // A server that is not ready is told nothing until it is.
    edit(&mut core, &key, &mut file, "later");
    assert!(waiting(&core, &key).is_empty());

    let spawns = link_counting_spawns(&mut core, Vec::new(), false);
    core.reconcile_language_servers(&[]).unwrap();
    assert_eq!(spawns.load(Ordering::SeqCst), 1);
}
