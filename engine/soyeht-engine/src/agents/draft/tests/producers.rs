//! The producers of `pane.queued` outside the agent methods, met by a draft. The other two, a
//! pull request's feedback and a loop's tick, queue nothing while there is one.

use super::PANE;
use crate::{
    editor::test_fixture::EditorFixture, ports::StorePort, tasks::task_fixture, test_panes,
};
use serde_json::{Value, json};
use soyeht_protocol::{Actor, Blocking, BlockingKind, FileAuthor, Role, TaskState, event, method};
use soyeht_store::{database::Event, editor::EditorAgentReview};

const SCRIPT: &str = "Writing/Screenplays/night-train.fountain";

/// Makes one producer queue a prompt in the pane.
type Produce = fn(&mut EditorFixture);

#[tokio::test]
async fn each_producer_says_the_draft_holds_the_queue_and_names_all_of_it() {
    let producers: [(&str, Produce); 4] = [
        ("a task retried", retries_a_blocked_task),
        ("a variant asked for", asks_for_a_variant),
        ("a review comment", comments_on_a_review),
        ("a chief's notice", tells_a_chief),
    ];
    for (name, produce) in producers {
        let script = "INT. STATION - NIGHT\n\nANA\nWhat time is it?\n";
        let mut fixture = EditorFixture::new(&[(SCRIPT, script), ("notes.txt", "one\n")]).await;
        let (project, workspace) = (fixture.project(), fixture.workspace_id.clone());
        test_panes::insert_agent_pane(&mut fixture.core, &project, PANE, &workspace);
        // Something waits already, so that an event naming only the new prompt shows.
        fixture.call(
            method::PANE_PROMPT,
            json!({"paneId":PANE,"text":"waiting","origin":"automatic","idempotencyKey":"waiting"}),
        );
        fixture.call(
            method::PANE_DRAFT,
            json!({"paneId":PANE,"active":true,"idempotencyKey":"draft"}),
        );

        produce(&mut fixture);

        let queue = &fixture.core.agents.agent(PANE).state.queue;
        let ids: Vec<&str> = queue
            .iter()
            .map(|prompt| prompt.prompt_id.as_str())
            .collect();
        assert_eq!(ids.len(), 2, "{name}");
        let ids = json!(ids);
        let events = fixture.core.store.replay(0).unwrap().1;
        let told = events
            .iter()
            .rev()
            .find(|found| found.method == event::PANE_QUEUED)
            .unwrap();
        assert_eq!(told.params["draft"], true, "{name}");
        assert_eq!(told.params["promptIds"], ids, "{name}");
    }
}

/// Stores `task`, in the fixture's workspace, and what `also` writes with it.
fn store_task(
    fixture: &mut EditorFixture,
    mut task: soyeht_protocol::Task,
    also: impl FnOnce(&soyeht_store::database::Change<'_>, &str) -> soyeht_store::database::Result<()>,
) {
    task.workspace_id.clone_from(&fixture.workspace_id);
    StorePort::mutate(&mut fixture.core.store, "test", "task", "seed", |change| {
        change.insert_task(&task)?;
        also(change, &task.workspace_id)?;
        Ok((json!({}), Vec::<(String, Value)>::new()))
    })
    .unwrap();
}

fn retries_a_blocked_task(fixture: &mut EditorFixture) {
    let mut task = task_fixture(TaskState::InProgress);
    task.owner_pane_id = Some(PANE.into());
    task.blocking = Some(Blocking {
        kind: BlockingKind::ExternalError,
        reason: "service unavailable".into(),
        dependency_task_id: None,
        retry_count: Some(0),
    });
    let task_id = task.task_id.clone();
    store_task(fixture, task, |change, workspace| {
        change.schedule_task_retry(workspace, &task_id, 0)
    });
    fixture.core.advance_task_blocking().unwrap();
}

fn asks_for_a_variant(fixture: &mut EditorFixture) {
    let workspace = fixture.workspace_id.clone();
    let opened = fixture.call(
        method::WRITING_DOCUMENT_OPEN,
        json!({"workspaceId":workspace,"path":SCRIPT,"kind":"screenplay","idempotencyKey":"open"}),
    );
    let file = &opened["document"]["file"];
    fixture.call(
        method::WRITING_VARIANT_REQUEST,
        json!({"fileId":file["fileId"],"lineId":"element-3","baseRevision":file["revision"],
            "agentPaneId":PANE,"instruction":"Quieter.","idempotencyKey":"variant"}),
    );
}

/// A person's comment on what the agent wrote in a file.
fn comments_on_a_review(fixture: &mut EditorFixture) {
    let file = fixture.open("notes.txt", false)["file"].clone();
    let review = EditorAgentReview {
        file_id: file["fileId"].as_str().unwrap().into(),
        revision: file["revision"].as_str().unwrap().parse().unwrap(),
        pane_id: PANE.into(),
        author: FileAuthor {
            actor: Actor {
                role: Role::Agent,
                client: "agent-session".into(),
                device_id: None,
                pane_id: Some(PANE.into()),
            },
            name: PANE.into(),
        },
        baseline_text: String::new(),
        updated_ms: 1,
    };
    StorePort::mutate(
        &mut fixture.core.store,
        "test",
        "review",
        "seed",
        |change| {
            change.save_editor_agent_review(&review)?;
            Ok((json!({}), Vec::<(String, Value)>::new()))
        },
    )
    .unwrap();
    fixture.call(
        method::EDITOR_REVIEW_COMMENT,
        json!({"fileId":file["fileId"],"body":"Name it.","idempotencyKey":"comment",
            "range":{"start":{"line":0,"column":0},"end":{"line":0,"column":3}}}),
    );
}

/// The pane is the chief of its workspace and hears that a task an agent made has ended.
fn tells_a_chief(fixture: &mut EditorFixture) {
    fixture.core.agents.get_mut(PANE).unwrap().state.mcp_role = Role::Chief;
    let mut task = task_fixture(TaskState::Completed);
    task.owner_pane_id = None;
    task.created_by = "lead".into();
    let task_id = task.task_id.clone();
    store_task(fixture, task, |_, _| Ok(()));
    let workspace = fixture.workspace_id.clone();
    fixture.core.task_notices().note(&[Event {
        id: 1,
        method: event::TASK_MOVED.into(),
        params: json!({"eventId":"1","at":"2026-12-10T00:00:00Z","workspaceId":workspace,
            "taskId":task_id,"actor":"you","from":"in_review","to":"completed","reason":"r"}),
    }]);
    crate::tasks::notices::advance(&mut fixture.core).unwrap();
}
