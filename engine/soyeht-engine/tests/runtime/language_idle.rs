//! How long a language server nothing needs keeps running (`limits.lspIdleGraceMs`), and what
//! keeps one needed.

use super::language_and_project_search::{
    assert_no_open_language_server, open_language_instances, trust_folder, wait_for_lsp_revision,
    wait_lsp_ready,
};
use super::*;

/// Lets a server nothing needs stop almost at once, instead of after the minutes of the grace.
pub(super) fn shorten_the_idle_grace(rig: &Rig) {
    fs::write(rig.path.join("test-language-idle-grace-ms"), "100").unwrap();
}

/// A trusted folder holding `main.rs`, `other.rs` and `notes.md`, as a workspace whose Rust
/// server is ready, with `main.rs` open in the preview pane `opened`.
struct Browsing {
    client: Client,
    rig: Rig,
    workspace: String,
    opened: Value,
}

fn browsing_main() -> Browsing {
    let rig = Rig::new();
    let mut client = rig.client();
    let repository = rig.path.join("idle-language-repository");
    fs::create_dir_all(&repository).unwrap();
    fs::write(repository.join("main.rs"), "fn main() {}\n").unwrap();
    fs::write(repository.join("other.rs"), "fn other() {}\n").unwrap();
    fs::write(repository.join("notes.md"), "notes\n").unwrap();
    let workspace = create_workspace(&mut client, "Idle", &repository, "idle-workspace");
    trust_folder(&rig, &workspace);
    let opened = open_preview(&mut client, &workspace, "main.rs");
    wait_lsp_ready(&mut client, &workspace, 1);
    Browsing {
        client,
        rig,
        workspace,
        opened,
    }
}

fn open_preview(client: &mut Client, workspace: &str, path: &str) -> Value {
    client.call(
        "file.open",
        json!({"workspaceId":workspace,"path":path,"preview":true,"idempotencyKey":format!("preview-{path}")}),
    )
}

fn close_pane(client: &mut Client, opened: &Value) {
    let pane = &opened["pane"]["paneId"];
    client.call(
        "pane.close",
        json!({"paneId":pane,"idempotencyKey":format!("close-{}", pane.as_str().unwrap())}),
    );
}

/// The process of the one language server: its instance and its pid.
fn server_process(rig: &Rig) -> (Value, Value) {
    let instances = open_language_instances(rig);
    assert_eq!(instances.len(), 1, "{instances:?}");
    (
        instances[0]["instance_id"].clone(),
        instances[0]["pid"].clone(),
    )
}

#[test]
fn an_editor_opened_again_within_the_grace_uses_the_same_process() {
    let Browsing {
        rig,
        mut client,
        workspace,
        ..
    } = browsing_main();
    let first = server_process(&rig);

    // Browsing: each preview replaces the one before it.
    open_preview(&mut client, &workspace, "notes.md");
    let other = open_preview(&mut client, &workspace, "other.rs");
    wait_lsp_ready(&mut client, &workspace, 1);
    assert_eq!(server_process(&rig), first);

    // Closed and opened again.
    close_pane(&mut client, &other);
    let reopened = client.call(
        "file.open",
        json!({"workspaceId":workspace,"path":"other.rs","idempotencyKey":"reopen-other"}),
    );
    wait_lsp_ready(&mut client, &workspace, 1);
    let symbols = client.call(
        "file.symbols",
        json!({"fileId":reopened["file"]["fileId"],"revision":reopened["file"]["revision"]}),
    );
    assert_eq!(symbols["items"][0]["name"], "main");
    assert_eq!(server_process(&rig), first);

    // A closed workspace has nothing to come back to: no grace.
    client.call(
        "workspace.close",
        json!({"workspaceId":workspace,"idempotencyKey":"close-idle-workspace"}),
    );
    assert_no_open_language_server(&rig);
}

#[test]
fn withdrawing_the_trust_of_a_folder_stops_an_idle_server_at_once() {
    let Browsing {
        rig,
        mut client,
        workspace,
        opened,
    } = browsing_main();
    close_pane(&mut client, &opened);
    assert_eq!(open_language_instances(&rig).len(), 1);

    super::language_and_project_search::decide_folder(&rig, &workspace, "restricted");

    assert_no_open_language_server(&rig);
}

#[test]
fn a_file_renamed_to_another_language_leaves_its_server_to_stop() {
    let Browsing {
        rig,
        mut client,
        workspace,
        ..
    } = browsing_main();
    // Nothing more comes from the server: only the rename can show that it is not needed.
    wait_for_lsp_revision(&rig, "1");
    shorten_the_idle_grace(&rig);

    client.call(
        "project.entry.rename",
        json!({"workspaceId":workspace,"from":"main.rs","to":"main.txt","idempotencyKey":"to-text"}),
    );

    assert_no_open_language_server(&rig);
}

#[test]
fn closing_an_editor_ends_the_requests_about_its_file() {
    let Browsing {
        rig,
        mut client,
        opened,
        ..
    } = browsing_main();
    shorten_the_idle_grace(&rig);
    // The request is written to a server that never gets it, so it is never answered.
    let hold = rig.path.join("test-hold-language-writes");
    fs::write(&hold, "").unwrap();
    let request = client.send(
        "file.symbols",
        json!({"fileId":opened["file"]["fileId"],"revision":"1"}),
    );

    close_pane(&mut client, &opened);

    let response = client.wait(request);
    assert_eq!(response["error"]["data"]["kind"], "not_found", "{response}");
    fs::remove_file(&hold).unwrap();
    assert_no_open_language_server(&rig);
}
