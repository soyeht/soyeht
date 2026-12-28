//! A delete runs as a job of its own: it ends whoever still waits for it, and it never closes a tab
//! that holds text the disk does not have.

use super::{races::tick_until, *};
use crate::{errors::Error, hooks::Hooks};
use serde_json::Value;
use soyeht_protocol::method;

/// Holds each delete just before its work on the disk.
struct HeldDeletes(Arc<Gate>);

impl Hooks for HeldDeletes {
    fn before_disk_work(&self, work: &str) {
        if work == method::PROJECT_ENTRY_DELETE {
            self.0.pass();
        }
    }
}

/// `main.rs` open, and a delete of it that has started and waits at the gate.
async fn deleting() -> (Rig, Arc<Gate>, crate::offload::Offload) {
    let mut rig = Rig::new().await;
    rig.fixture.core.background = Background::default();
    let gate = Arc::new(Gate::default());
    gate.arm();
    rig.fixture.core.hooks = Arc::new(HeldDeletes(Arc::clone(&gate)));
    let offload = Rig::waiting(asked(&mut rig));
    gate.wait_for_visitors(1);
    (rig, gate, offload)
}

/// The delete of `main.rs`, the same request every time.
fn asked(rig: &mut Rig) -> Outcome {
    let request = json!({
        "jsonrpc":"2.0","id":901,"method":"project.entry.delete",
        "params":{"workspaceId":rig.fixture.workspace_id,"path":"main.rs","permanent":true,
            "idempotencyKey":"the-delete"}
    });
    let connection = rig.fixture.connection.clone();
    rig.fixture.core.dispatch(&connection, request).unwrap()
}

fn end(rig: &mut Rig, gate: &Gate) {
    gate.release();
    tick_until(rig, "the delete never ended", |rig| {
        rig.fixture.core.project_deletes().is_empty()
    });
}

fn has_tab(rig: &mut Rig) -> bool {
    let workspace = rig.fixture.workspace_id.clone();
    let tabs = rig
        .fixture
        .call("editor.tabs.list", json!({"workspaceId":workspace}));
    !tabs["tabs"].as_array().unwrap().is_empty()
}

#[tokio::test]
async fn a_delete_that_outlasts_its_request_goes_on_and_its_answer_is_kept() {
    let (mut rig, gate, offload) = deleting().await;
    // What the server does when the work outlives the deadline.
    let (_, _, expire) = offload.into_parts();
    let late = expire(&mut rig.fixture.core).err().unwrap();
    assert!(matches!(late, Error::StaleVersion(_)));
    assert!(late.to_string().contains("still being deleted"), "{late}");
    assert!(has_tab(&mut rig) && rig.path().exists());

    end(&mut rig, &gate);
    assert!(!rig.path().exists());
    assert!(!has_tab(&mut rig), "the tab of the deleted file stayed");
    // Sent again, the request is told how the delete ended, and deletes nothing new.
    fs::write(rig.path(), "another\n").unwrap();
    let Outcome::Reply(reply) = asked(&mut rig) else {
        panic!("the stored answer was expected");
    };
    assert_eq!(reply["outcome"], "deleted");
    assert_eq!(gate.visitors(), 1);
    assert!(rig.path().exists());
}

#[tokio::test]
async fn text_typed_while_the_file_is_deleted_keeps_its_tab_and_can_be_saved_again() {
    let (mut rig, gate, _) = deleting().await;
    rig.type_at(5, " beta");

    end(&mut rig, &gate);
    assert!(!rig.path().exists());
    assert!(has_tab(&mut rig), "the tab closed with text nobody saved");
    assert_eq!(rig.file().draft_text.as_deref(), Some("alpha beta\n"));

    let file_id = rig.file_id.clone();
    rig.fixture.call("file.save", json!({"fileId":file_id}));
    tick_until(&mut rig, "the text was never saved", |rig| {
        rig.fixture.core.advance_editor().unwrap();
        fs::read_to_string(rig.path()).is_ok_and(|text| text == "alpha beta\n")
    });
}

#[tokio::test]
async fn a_file_opened_while_it_is_deleted_leaves_no_tab() {
    let (mut rig, gate, _) = deleting().await;
    races::close_tab(&mut rig);
    rig.fixture.open("main.rs", false);
    assert!(has_tab(&mut rig));

    end(&mut rig, &gate);
    assert!(!has_tab(&mut rig), "a tab points at a file that is gone");
}

#[tokio::test]
async fn a_delete_that_fails_closes_nothing_and_can_be_asked_again() {
    let (mut rig, gate, offload) = deleting().await;
    // Another program was faster.
    fs::remove_file(rig.path()).unwrap();
    gate.release();
    let failed = rig.answer(offload).err().unwrap();
    assert!(matches!(
        crate::errors::wire(failed).data.kind,
        soyeht_protocol::ErrorKind::NotFound
    ));
    assert!(has_tab(&mut rig));

    fs::write(rig.path(), "alpha\n").unwrap();
    let offload = Rig::waiting(asked(&mut rig));
    rig.finish_deleting(offload);
    assert!(!has_tab(&mut rig) && !rig.path().exists());
}

#[tokio::test]
async fn a_workspace_closed_while_its_file_is_deleted_ends_the_delete_too() {
    let (mut rig, gate, offload) = deleting().await;
    let workspace = rig.fixture.workspace_id.clone();
    rig.fixture.call(
        "workspace.close",
        json!({"workspaceId":workspace,"idempotencyKey":"close"}),
    );

    end(&mut rig, &gate);
    assert!(!rig.path().exists());
    let Outcome::Reply(reply) = offload.run_inline(&mut rig.fixture.core).unwrap() else {
        panic!("delete after workspace close should return its outcome");
    };
    assert_eq!(reply["outcome"], "deleted");
    // A repeat receives the stored receipt instead of failing on the closed workspace.
    let Outcome::Reply(repeated) = asked(&mut rig) else {
        panic!("stored receipt should answer repeat");
    };
    assert_eq!(repeated["outcome"], "deleted");
}

#[tokio::test]
async fn deleting_one_editor_file_keeps_editor_area_in_layout_for_remaining_tab() {
    let mut rig = Rig::new().await;
    fs::write(rig.fixture.project().join("other.rs"), "beta\n").unwrap();
    let other = rig.fixture.open("other.rs", false);
    let pane1 = rig.file().pane_id.unwrap();
    let pane2 = other["file"]["paneId"].as_str().unwrap().to_owned();
    let ws = rig.fixture.workspace_id.clone();
    let layout = json!({
        "version": 2, "mode": "custom",
        "tree": {"paneId": pane1, "kind": "editor"}
    });
    rig.fixture.call(
        "workspace.layout.set",
        json!({"workspaceId": ws, "layout": layout, "idempotencyKey": "set-layout"}),
    );
    rig.fixture.call(
        "project.entry.delete",
        json!({"workspaceId": ws, "path": "main.rs", "permanent": true, "idempotencyKey": "del"}),
    );
    let saved = crate::model::workspace(&rig.fixture.core.store, &ws).unwrap();
    assert_eq!(saved.layout["tree"]["paneId"], pane2);
}

/// The requests behind a delete go on only once it refuses the ones it clashes with.
#[tokio::test]
async fn a_delete_that_waits_for_a_save_keeps_its_place_until_it_started() {
    let mut rig = Rig::typed_over_a_held_disk().await;
    let gate = Arc::new(Gate::default());
    gate.arm();
    rig.fixture.core.hooks = Arc::new(HeldDeletes(Arc::clone(&gate)));

    let mut wait = Rig::waiting(asked(&mut rig));
    rig.writes.release();
    while rig.fixture.core.project_deletes().is_empty() {
        assert!(!wait.is_concurrent(), "the requests behind it went on");
        end_jobs(&rig.fixture.core, &rig.disks());
        let (_, work, _) = wait.into_parts();
        wait = Rig::waiting(work()(&mut rig.fixture.core).unwrap());
    }
    assert!(wait.is_concurrent());
    end(&mut rig, &gate);
}

/// What a request finds out about a delete it did not ask for.
#[tokio::test]
async fn another_workspace_on_the_folder_is_refused_too() {
    let (mut rig, gate, _) = deleting().await;
    let project = rig.fixture.project();
    let other = rig.fixture.call(
        "workspace.create",
        json!({"name":"again","path":project,"idempotencyKey":"again"}),
    )["workspace"]["workspaceId"]
        .clone();
    let refused: Result<Value, _> = rig.fixture.try_call(
        "project.entry.rename",
        json!({"workspaceId":other,"from":"main.rs","to":"moved.rs","idempotencyKey":"move"}),
    );
    assert!(
        matches!(refused, Err(Error::StaleVersion(_))),
        "{refused:?}"
    );
    end(&mut rig, &gate);
    assert!(!project.join("moved.rs").exists());
}
