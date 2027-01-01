use super::*;
use crate::{
    tasks::rules::tests::{attempt_fixture, task_fixture},
    test_panes::{Answering, connect_as, core_with_workspace, insert_agent_pane},
};
use soyeht_protocol::{Attempt, Comment, TaskMove, TaskState, event, limits};
use soyeht_ptyd::wire::{Instance, Request, Response};
use std::sync::{Arc, Mutex};

mod moved_away;
mod retry;
mod worktree_step;

const WORKSPACE: &str = "workspace-1";

fn comment(task: &str, n: usize, text: String) -> Comment {
    Comment {
        comment_id: format!("c{n}"),
        task_id: task.into(),
        author: "you".into(),
        text,
        at: "2026-09-11T00:00:00Z".into(),
    }
}

fn opened(pane: Option<&str>) -> DispatchCheckpoint {
    DispatchCheckpoint {
        stage: "pane_opened".into(),
        worktree_path: Some("/work/task".into()),
        branch: Some("task/work".into()),
        pane_id: pane.map(Into::into),
    }
}

fn open_attempt(n: u32, pane: Option<&str>) -> Attempt {
    Attempt {
        n,
        pane_id: pane.unwrap_or("none").into(),
        ..attempt_fixture(&task_fixture(TaskState::InProgress))
    }
}

/// A core with the tasks `A-1` and `A-2`, each claimed by an idle agent pane and with its
/// dispatch at `pane_opened`, after the task `A-0`, whose checkpoint names no pane and so
/// cannot advance. `comments` belong to `A-1`.
fn core_with_claimed_tasks(comments: Vec<Comment>) -> (Core, std::path::PathBuf) {
    let (mut core, directory) = core_with_workspace(WORKSPACE);
    for pane in ["pane-1", "pane-2"] {
        insert_agent_pane(&mut core, &directory, pane, WORKSPACE);
    }
    let rows = [
        ("A-0", None),
        ("A-1", Some("pane-1")),
        ("A-2", Some("pane-2")),
    ];
    StorePort::mutate(&mut core.store, "test", "tasks", "seed-tasks", |change| {
        for (id, pane) in rows {
            let mut task = task_fixture(TaskState::InProgress);
            task.workspace_id = WORKSPACE.into();
            task.task_id = id.into();
            task.owner_pane_id = pane.map(Into::into);
            change.insert_task(&task)?;
            change.insert_attempt(WORKSPACE, id, &open_attempt(task.current_attempt, pane))?;
            change.insert_move(
                WORKSPACE,
                id,
                &TaskMove {
                    actor: "you".into(),
                    from: TaskState::Todo,
                    to: TaskState::InProgress,
                    reason: "claimed".into(),
                    at: "2026-09-11T00:00:00Z".into(),
                },
            )?;
            change.save_dispatch_checkpoint(WORKSPACE, id, &opened(pane))?;
        }
        for item in &comments {
            change.insert_comment(WORKSPACE, "A-1", item)?;
        }
        Ok((json!({}), Vec::new()))
    })
    .unwrap();
    (core, directory)
}

/// A core with the task `A-1`, in progress with no owner and a dispatch checkpoint that names no
/// pane, so its dispatch cannot advance.
fn core_with_waiting_dispatch() -> (Core, std::path::PathBuf) {
    let (mut core, directory) = core_with_workspace(WORKSPACE);
    StorePort::mutate(
        &mut core.store,
        "test",
        "tasks",
        "seed-waiting-dispatch",
        |change| {
            let mut task = task_fixture(TaskState::InProgress);
            task.workspace_id = WORKSPACE.into();
            task.task_id = "A-1".into();
            task.owner_pane_id = None;
            change.insert_task(&task)?;
            // Its checkpoint names no pane, so the dispatch cannot advance.
            change.save_dispatch_checkpoint(WORKSPACE, "A-1", &opened(None))?;
            Ok((json!({}), Vec::new()))
        },
    )
    .unwrap();
    (core, directory)
}

fn stage(core: &Core, task: &str) -> String {
    core.store
        .dispatch_checkpoint(WORKSPACE, task)
        .unwrap()
        .unwrap()
        .stage
}

fn first_text(core: &Core, pane: &str) -> String {
    let queue = &core.agents.agent(pane).state.queue;
    assert_eq!(queue.len(), 1, "{pane} holds its first prompt");
    queue[0].text.clone()
}

#[test]
fn a_task_with_more_comments_than_a_prompt_holds_still_gets_its_first_prompt() {
    let many = (0..210)
        .map(|n| comment("A-1", n, format!("note {n} {}", "x".repeat(400))))
        .collect();
    let (mut core, directory) = core_with_claimed_tasks(many);

    core.advance_task_dispatches().unwrap();

    assert_eq!(stage(&core, "A-1"), "prompt_accepted");
    let text = first_text(&core, "pane-1");
    assert!(text.len() <= limits::PROMPT_BYTES);
    assert!(text.contains("earlier comments omitted"));
    assert!(text.contains("note 209 "), "the newest comment is kept");
    crate::test_paths::remove_after(core, directory);
}

#[test]
fn a_comment_longer_than_a_prompt_is_cut_and_the_task_is_dispatched() {
    let (mut core, directory) = core_with_claimed_tasks(vec![comment(
        "A-1",
        1,
        "y".repeat(limits::PROMPT_BYTES + 1),
    )]);

    core.advance_task_dispatches().unwrap();

    assert_eq!(stage(&core, "A-1"), "prompt_accepted");
    assert!(first_text(&core, "pane-1").len() <= limits::PROMPT_BYTES);
    crate::test_paths::remove_after(core, directory);
}

#[test]
fn a_dispatch_row_that_cannot_advance_does_not_stop_the_rows_after_it() {
    let (mut core, directory) = core_with_claimed_tasks(Vec::new());

    // `A-0` sorts first and its checkpoint names no pane.
    core.advance_task_dispatches().unwrap();

    assert_eq!(stage(&core, "A-0"), "pane_opened");
    assert_eq!(stage(&core, "A-1"), "prompt_accepted");
    assert_eq!(stage(&core, "A-2"), "prompt_accepted");
    assert!(first_text(&core, "pane-2").contains("# Do the work"));
    crate::test_paths::remove_after(core, directory);
}

#[test]
fn a_dispatch_row_that_waits_rests_for_the_retry_delay() {
    let (mut core, directory) = core_with_waiting_dispatch();

    core.advance_task_dispatches().unwrap();

    crate::tasks::assert_poll_rests_for_retry(&core);
    crate::test_paths::remove_after(core, directory);
}

#[test]
fn a_store_write_ends_the_rest_of_a_task_poll_that_is_waiting() {
    let (mut core, directory) = core_with_waiting_dispatch();

    core.advance_task_dispatches().unwrap();
    crate::tasks::assert_poll_rests_for_retry(&core);

    // Any write ends the rest: the poll asks again now, not at its retry delay.
    StorePort::mutate(
        &mut core.store,
        "test",
        "tasks-write",
        "write-another-row",
        |change| {
            let mut task = task_fixture(TaskState::Todo);
            task.workspace_id = WORKSPACE.into();
            task.task_id = "A-2".into();
            task.owner_pane_id = None;
            change.insert_task(&task)?;
            Ok((json!({}), Vec::new()))
        },
    )
    .unwrap();

    assert_eq!(
        core.store.next_poll_wait(core.now_ms()),
        Some(std::time::Duration::ZERO),
        "a store write ends the rest of the waiting poll"
    );
    crate::test_paths::remove_after(core, directory);
}

#[test]
fn the_caller_gets_the_error_of_its_own_row_and_not_the_error_of_another() {
    let (mut core, directory) = core_with_claimed_tasks(Vec::new());

    // `A-0` cannot advance. A caller of `A-1` is not told, and `A-2` still advances.
    core.advance_dispatches_for(WORKSPACE, "A-1").unwrap();
    assert_eq!(stage(&core, "A-1"), "prompt_accepted");
    assert_eq!(stage(&core, "A-2"), "prompt_accepted");
    assert_eq!(stage(&core, "A-0"), "pane_opened");

    // The caller of the failing row gets its failure, as before.
    let error = core.advance_dispatches_for(WORKSPACE, "A-0").unwrap_err();
    assert_eq!(
        errors::kind(&error),
        soyeht_protocol::ErrorKind::InternalError
    );
    crate::test_paths::remove_after(core, directory);
}

/// [`core_with_claimed_tasks`] with `A-1` waiting for the supervisor link: it has its worktree and
/// a reserved pane that never ran.
fn core_with_dispatch_waiting_for_a_link() -> (Core, std::path::PathBuf) {
    let (mut core, directory) = core_with_claimed_tasks(Vec::new());
    let reserved = DispatchCheckpoint {
        stage: "worktree_created".into(),
        ..opened(Some("pane-1"))
    };
    core.store
        .record_dispatch_checkpoint(WORKSPACE, "A-1", &reserved)
        .unwrap();
    core.agents.get_mut("pane-1").unwrap().state.session_id = None;
    assert!(core.ptyd.is_none());
    (core, directory)
}

/// Links a supervisor that starts every process, and gives the folder of each start.
fn link_starting_supervisor(core: &mut Core) -> Arc<Mutex<Vec<String>>> {
    let started = Arc::new(Mutex::new(Vec::new()));
    let starts = Arc::clone(&started);
    core.link_supervisor(Box::new(Answering(move |request| match request {
        Request::Spawn(spawn) => {
            starts.lock().unwrap().push(spawn.cwd.clone());
            Ok(Response::Instance(Instance {
                instance_id: "process".into(),
                supervisor_id: "answering".into(),
                spawn,
                pid: 7,
                closed: false,
                exit_code: None,
            }))
        }
        _ => Ok(Response::Ok),
    })));
    started
}

fn advance_twice(core: &mut Core) {
    for _ in 0..2 {
        core.advance_task_dispatches().unwrap();
        core.apply_background();
    }
}

/// The person takes `A-1` back with `method`; the task has no owner after it.
fn take_back(core: &mut Core, method: &str, mut params: Value) -> Task {
    let person = connect_as(core, Role::HumanLocal, None);
    params["idempotencyKey"] = json!("take-back");
    let request = json!({"jsonrpc":"2.0","id":"back","method":method,"params":params});
    assert!(matches!(
        core.dispatch(&person, request).unwrap(),
        Outcome::Reply(_)
    ));
    let task = claimed(core);
    assert_eq!(
        (&task.state, &task.owner_pane_id),
        (&TaskState::Todo, &None)
    );
    task
}

fn claimed(core: &Core) -> Task {
    super::super::api::task(&core.store, WORKSPACE, "A-1").unwrap()
}

#[test]
fn a_dispatch_without_a_supervisor_link_is_taken_and_starts_its_pane_once_there_is_one() {
    let (mut core, directory) = core_with_dispatch_waiting_for_a_link();

    // The caller is not told of a failure: nothing was lost and the dispatch goes on by itself.
    core.advance_dispatches_for(WORKSPACE, "A-1").unwrap();
    assert_eq!(stage(&core, "A-1"), "worktree_created");

    let started = link_starting_supervisor(&mut core);
    advance_twice(&mut core);

    assert_eq!(stage(&core, "A-1"), "prompt_accepted");
    assert_eq!(*started.lock().unwrap(), ["/work/task"]);
    assert!(first_text(&core, "pane-1").contains("# Do the work"));
    crate::test_paths::remove_after(core, directory);
}

#[test]
fn a_task_taken_back_while_its_dispatch_waits_for_a_link_is_not_given_to_its_pane() {
    for (written_to, linked) in [(false, false), (true, false), (false, true), (true, true)] {
        let (mut core, directory) = core_with_dispatch_waiting_for_a_link();
        let before = linked.then(|| link_starting_supervisor(&mut core));
        if written_to {
            let running = core.agents.get_mut("pane-1").unwrap();
            running.state.next_message_seq = 1;
        }
        let back = take_back(
            &mut core,
            method::TASK_MOVE,
            json!({"workspaceId":WORKSPACE,"taskId":"A-1","state":"todo","reason":"not now"}),
        );

        // With the move: a dispatch before the next tick would forget the pane.
        assert_eq!(core.panes["pane-1"].stored.closed, !written_to);
        if let Some(started) = &before {
            core.apply_background();
            assert_eq!(started.lock().unwrap().len(), usize::from(written_to));
        }
        let started = before.unwrap_or_else(|| link_starting_supervisor(&mut core));
        advance_twice(&mut core);

        assert_eq!(claimed(&core), back, "the task stays as the person left it");
        assert!(core.agents.agent("pane-1").state.queue.is_empty());
        // The pane was only for the task and closes. One a person wrote in starts in its own folder.
        assert_eq!(core.panes["pane-1"].stored.closed, !written_to);
        let folders = started.lock().unwrap().clone();
        let own = written_to.then(|| directory.to_string_lossy().into_owned());
        assert_eq!(folders, Vec::from_iter(own));
        assert_eq!(stage(&core, "A-1"), "prompt_accepted", "the row is done");
        crate::test_paths::remove_after(core, directory);
    }
}

#[test]
fn a_dispatch_whose_pane_was_closed_while_it_waited_for_a_link_is_done_and_starts_nothing() {
    let (mut core, directory) = core_with_dispatch_waiting_for_a_link();
    let back = take_back(&mut core, method::PANE_CLOSE, json!({"paneId":"pane-1"}));

    let started = link_starting_supervisor(&mut core);
    advance_twice(&mut core);

    assert_eq!(claimed(&core), back);
    assert_eq!(*started.lock().unwrap(), Vec::<String>::new());
    assert_eq!(stage(&core, "A-1"), "prompt_accepted", "the row is done");
    crate::test_paths::remove_after(core, directory);
}

#[test]
fn reclaiming_the_same_task_still_waits_for_idle_and_restarts_the_pane_session() {
    for recovered in [false, true] {
        let (mut core, directory) = core_with_dispatch_waiting_for_a_link();
        let program = std::env::current_exe().unwrap();
        let entry = json!([{"id":"test","name":"Test","command":program,"args":[],"version":"1"}]);
        std::fs::write(directory.join("harnesses.json"), entry.to_string()).unwrap();

        let pane = core.panes.get_mut("pane-1").unwrap();
        pane.stored.pane.cwd = "/work/task".into();
        pane.stored.pane.name = "Do the work".into();
        // One recovered in its first turn is idle before its session is open again.
        pane.stored.pane.state = if recovered {
            PaneState::Idle
        } else {
            PaneState::Working
        };
        pane.stored.instance_id = Some("prior-instance".into());
        pane.stored.supervisor_id = Some("answering".into());
        let before_generation = pane.stored.pane.generation;
        let state = &mut core.agents.get_mut("pane-1").unwrap().state;
        state.session_id = Some("prior-session".into());
        state.has_finished_turn = false;
        if recovered {
            state.phase = crate::agents::state::Phase::Opening;
        }
        let started = link_starting_supervisor(&mut core);

        core.advance_task_dispatches().unwrap();
        assert_eq!(stage(&core, "A-1"), "worktree_created");
        assert_eq!(
            core.pane("pane-1").unwrap().stored.pane.generation,
            before_generation
        );
        assert!(started.lock().unwrap().is_empty());

        core.panes.get_mut("pane-1").unwrap().stored.pane.state = PaneState::Idle;
        let state = &mut core.agents.get_mut("pane-1").unwrap().state;
        state.phase = crate::agents::state::Phase::Ready;
        state.has_finished_turn = !recovered;
        core.clock = Arc::new(crate::ports::testing::FixedClock(core.now_ms() + 2_000));
        core.advance_task_dispatches().unwrap();

        assert_eq!(stage(&core, "A-1"), "prompt_accepted");
        assert_eq!(
            core.pane("pane-1").unwrap().stored.pane.generation,
            before_generation + 1
        );
        assert!(core.agents.agent("pane-1").state.session_id.is_none());
        assert_eq!(*started.lock().unwrap(), ["/work/task"]);
        assert!(first_text(&core, "pane-1").contains("# Do the work"));
        crate::test_paths::remove_after(core, directory);
    }
}

#[test]
fn reserving_an_unowned_in_review_task_clears_review_badge() {
    let (mut core, directory) = core_with_workspace(WORKSPACE);
    insert_agent_pane(&mut core, &directory, "pane-1", WORKSPACE);
    let mut task = task_fixture(TaskState::InReview);
    task.workspace_id = WORKSPACE.into();
    task.task_id = "A-1".into();
    task.owner_pane_id = None;
    task.review_badge = Some(soyeht_protocol::TaskReviewBadge::YourTurn);
    let preset = TaskExecutor {
        workspace_default: false,
        harness: Some("test".into()),
        model: Some("model".into()),
        effort: None,
        permission_mode: None,
    };
    StorePort::mutate(&mut core.store, "test", "res-badge", "seed", |change| {
        change.insert_task(&task)?;
        let reserved = change.reserve_task(
            WORKSPACE,
            "A-1",
            &preset,
            &TaskReservation {
                pane_id: "pane-1",
                harness: "test",
                model: "model",
                started_at: "2026-09-11T00:00:00Z",
            },
        )?;
        assert_eq!(reserved.state, TaskState::InProgress);
        assert_eq!(reserved.review_badge, None);
        Ok((json!({}), Vec::new()))
    })
    .unwrap();
    let stored = core.store.task(WORKSPACE, "A-1").unwrap().unwrap();
    assert_eq!(stored.review_badge, None);
    crate::test_paths::remove_after(core, directory);
}

#[test]
fn restarting_a_task_pane_disconnects_running_subagents() {
    use crate::agents::subagents::{self, Scope, Spawn};
    use soyeht_acp::subagents::Spawned;
    use soyeht_protocol::SubagentStatus;

    let (mut core, directory) = core_with_dispatch_waiting_for_a_link();
    retry::install_harness(&directory);
    let mut saved = core.pane("pane-1").unwrap().stored.clone();
    saved.pane.state = PaneState::Idle;
    saved.instance_id = Some("prior-instance".into());
    saved.supervisor_id = Some("answering".into());
    let mut state = core.agent_state("pane-1").unwrap();
    state.session_id = Some("prior-session".into());
    state.phase = crate::agents::state::Phase::Ready;
    let mut changes = Changes::default();
    subagents::spawned(
        &core.store,
        "pane-1",
        saved.pane.generation,
        &mut state,
        Spawned {
            session_id: "child-1".into(),
            name: "Explore".into(),
            task: "Look".into(),
        },
        Spawn {
            owner: Scope::Parent,
            timestamp: Some("now"),
        },
        &mut changes,
    )
    .unwrap();
    core.commit_agent(saved, state, changes, None, json!({}))
        .unwrap();
    assert!(subagents::any_running(&core.agent_state("pane-1").unwrap()));
    link_starting_supervisor(&mut core);

    core.advance_task_dispatches().unwrap();

    assert_eq!(stage(&core, "A-1"), "prompt_accepted");
    assert!(!subagents::any_running(
        &core.agent_state("pane-1").unwrap()
    ));
    let items = core
        .store
        .agent_transcript("pane-1", None, 20)
        .unwrap()
        .items;
    let row = items
        .iter()
        .find(|item| {
            item.subagent
                .as_ref()
                .is_some_and(|run| run.subagent_id == "child-1")
        })
        .expect("subagent row");
    assert!(row.complete);
    assert_eq!(
        row.subagent.as_ref().unwrap().status,
        SubagentStatus::Disconnected
    );
    crate::test_paths::remove_after(core, directory);
}
