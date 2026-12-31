//! A dispatch whose pane cannot get its harness. Background work runs inline here and the clock is
//! set by hand, so each step is one try.

use super::*;
use crate::{ports::testing::FixedClock, spawn_retry::MAX_ATTEMPTS};
use soyeht_protocol::{AttemptResult, ErrorKind, LoopConfig, LoopStopWhen};

const FIRST: &str = "The pane of this task could not start: Harness is not configured";
const LAST: &str = "returned: its pane could not start: Harness is not configured";

/// The harness of the panes of `core_with_claimed_tasks`, with a program that is there.
pub(super) fn install_harness(directory: &Path) {
    let program = std::env::current_exe().unwrap();
    let entry = json!([{"id":"test","name":"Test","command":program,"args":[],"version":"1"}]);
    std::fs::write(directory.join("harnesses.json"), entry.to_string()).unwrap();
}

/// `A-1` claimed by the idle `pane-1`, which has to start again in the worktree, and no harness that
/// it could start: `harnesses.json` does not name it.
fn core_with_a_pane_to_start_again() -> (Core, std::path::PathBuf, Arc<Mutex<Vec<String>>>) {
    let (mut core, directory) = core_with_dispatch_waiting_for_a_link();
    let state = &mut core.agents.get_mut("pane-1").unwrap().state;
    state.session_id = Some("session".into());
    state.has_finished_turn = true;
    let started = link_starting_supervisor(&mut core);
    (core, directory, started)
}

/// The tick, long enough after the one before for any wait to be over.
pub(super) fn try_again(core: &mut Core) {
    core.clock = Arc::new(FixedClock(core.now_ms() + 60_000));
    core.advance_task_dispatches().unwrap();
}

/// What was said on the task, the oldest first.
pub(super) fn comments(core: &Core) -> Vec<String> {
    let comments = core.store.task_comments(WORKSPACE, "A-1", None, 10);
    comments
        .unwrap()
        .into_iter()
        .rev()
        .map(|comment| comment.text)
        .collect()
}

/// The tries of `A-1`, which `pane-1` holds, all fail with `first` said on the task, and it goes back
/// to the list with `last`.
pub(super) fn assert_failed_tries_end_the_claim(core: &mut Core, first: &str, last: &str) {
    let expected = (first, last);

    try_again(core);
    let first = comments(core);
    assert_eq!(first.len(), 1, "{first:?}");
    assert!(first[0].starts_with(expected.0), "{first:?}");

    for _ in 2..MAX_ATTEMPTS {
        try_again(core);
        let task = claimed(core);
        assert_eq!(task.owner_pane_id.as_deref(), Some("pane-1"));
        assert_eq!(comments(core), first, "one failure is told once");
    }

    try_again(core);
    let task = claimed(core);
    assert_eq!((task.state, task.owner_pane_id), (TaskState::Todo, None));
    let told = comments(core);
    assert_eq!(told.len(), 2, "{told:?}");
    assert!(told[1].starts_with(expected.1), "{told:?}");
    let attempts = core.store.task_attempts(WORKSPACE, "A-1").unwrap();
    assert_eq!(attempts[0].result, Some(AttemptResult::Returned));
    assert_eq!(attempts[0].summary.as_ref(), Some(&told[1]));
    assert_eq!(stage(core, "A-1"), "prompt_accepted", "the row is done");

    try_again(core);
    assert_eq!(comments(core), told, "nothing goes on after the end");
}

/// `A-1` reached `pane-1`, which started once, after one failure that was told.
pub(super) fn assert_dispatched_once(core: &Core, started: &Mutex<Vec<String>>) {
    assert_eq!(stage(core, "A-1"), "prompt_accepted");
    assert_eq!(*started.lock().unwrap(), ["/work/task"]);
    assert_eq!(claimed(core).owner_pane_id.as_deref(), Some("pane-1"));
    assert_eq!(core.agents.agent("pane-1").state.queue.len(), 1);
    assert_eq!(comments(core).len(), 1, "only the first failure");
}

#[test]
fn a_pane_that_cannot_start_again_loses_its_task_and_the_task_says_why() {
    let (mut core, directory, started) = core_with_a_pane_to_start_again();
    assert_failed_tries_end_the_claim(&mut core, FIRST, LAST);
    assert_eq!(*started.lock().unwrap(), Vec::<String>::new());
    crate::test_paths::remove_after(core, directory);
}

#[test]
fn a_task_whose_pane_is_gone_and_cannot_be_made_again_goes_back_to_the_list() {
    let (mut core, directory, _) = core_with_a_pane_to_start_again();
    core.panes.remove("pane-1");
    // With no pane to ask, the harness is the one the task names.
    let mut task = claimed(&core);
    let version = task.version;
    task.version += 1;
    task.executor = Some(TaskExecutor {
        workspace_default: false,
        harness: Some("test".into()),
        model: None,
        effort: None,
        permission_mode: None,
    });
    StorePort::mutate(&mut core.store, "test", "executor", "executor", |change| {
        change.replace_task(&task, version)?;
        Ok((json!({}), Vec::new()))
    })
    .unwrap();
    assert_failed_tries_end_the_claim(&mut core, FIRST, LAST);
    crate::test_paths::remove_after(core, directory);
}

#[test]
fn a_harness_that_is_back_at_the_second_try_starts_the_pane_once() {
    let (mut core, directory, started) = core_with_a_pane_to_start_again();
    try_again(&mut core);

    assert_eq!(stage(&core, "A-1"), "worktree_created");
    install_harness(&directory);
    for _ in 0..3 {
        try_again(&mut core);
    }

    assert_dispatched_once(&core, &started);
    crate::test_paths::remove_after(core, directory);
}

#[test]
fn a_repeated_dispatch_is_answered_with_the_failure_its_pane_waits_after() {
    let (mut core, directory, _) = core_with_a_pane_to_start_again();
    let person = connect_as(&mut core, Role::HumanLocal, None);
    let raw = json!({"workspaceId":WORKSPACE,"taskId":"A-1","idempotencyKey":"same",
        "preset":{"workspaceDefault":false,"harness":"test"}});
    // The answer the request got when it made the dispatch.
    let made = json!({"paneId":"pane-1"});
    let stored = made.clone();
    core.mutate(&person, method::TASK_DISPATCH, &raw, move |_| {
        Ok((stored, Vec::new()))
    })
    .unwrap();
    try_again(&mut core);
    // Nothing is written by this one, so the rows rest and the repeat does not look at them.
    core.advance_task_dispatches().unwrap();
    crate::tasks::assert_poll_rests_for_retry(&core);

    let refused = core.task_dispatch(&person, &raw).map(drop).unwrap_err();
    assert_eq!(errors::kind(&refused), ErrorKind::HarnessUnavailable);

    install_harness(&directory);
    try_again(&mut core);
    let Outcome::Reply(reply) = core.task_dispatch(&person, &raw).unwrap() else {
        panic!("a reply")
    };
    assert_eq!(reply, made);
    crate::test_paths::remove_after(core, directory);
}

/// `pane-1` takes the first task to do, as `task.next` does, and its dispatch is at `stage`.
fn claim_again(core: &mut Core, key: &str, stage: &str) {
    StorePort::mutate(&mut core.store, "test", key, "claim", |change| {
        let task = change
            .reserve_next_task(WORKSPACE, "pane-1", "test", "model", "2026-09-11T00:00:00Z")?
            .expect("a task to do");
        assert_eq!(task.task_id, "A-1");
        let checkpoint = DispatchCheckpoint {
            stage: stage.into(),
            ..opened(Some("pane-1"))
        };
        change.save_dispatch_checkpoint(WORKSPACE, "A-1", &checkpoint)?;
        Ok((json!({}), Vec::new()))
    })
    .unwrap();
}

fn loop_is_on(core: &Core) -> bool {
    core.store.loop_config("pane-1").unwrap().unwrap().0.enabled
}

/// `pane-1` has a loop with no limit, which ends once three tasks in a row did not get past `stage`.
pub(super) fn assert_three_lost_tasks_end_the_loop(core: &mut Core, stage: &str) {
    let endless = LoopConfig {
        prompt: "pull the next task".into(),
        interval: 60,
        max_rounds: 0,
        stop_when: LoopStopWhen::ExplicitOff,
        enabled: true,
        rounds: Some(0),
        empty_results: Some(0),
    };
    StorePort::mutate(&mut core.store, "test", "loop", "loop", |change| {
        change.save_loop_config("pane-1", &endless, 0)?;
        Ok((json!({}), Vec::new()))
    })
    .unwrap();

    for round in 1..=3 {
        if round > 1 {
            claim_again(core, &format!("claim-{round}"), stage);
        }
        assert!(loop_is_on(core), "round {round}");
        for _ in 0..MAX_ATTEMPTS {
            try_again(core);
        }
        assert_eq!(claimed(core).owner_pane_id, None, "round {round}");
    }

    assert!(!loop_is_on(core));
    assert_eq!(comments(core).len(), 6);
}

#[test]
fn a_loop_whose_setting_the_store_refused_still_counts_the_tasks_its_pane_lost() {
    let (mut core, directory, _) = core_with_a_pane_to_start_again();
    core.supervisor_retry
        .dispatch_retries
        .lost
        .insert("pane-1".into(), 2);
    let person = connect_as(&mut core, Role::HumanLocal, None);
    let params = json!({"paneId":"pane-1","prompt":"go on","interval":60,"maxRounds":3,
        "stopWhen":"round_limit","enabled":true,"idempotencyKey":"loop"});
    let refusing = soyeht_store::test_support::refuse_commits();
    core.loop_set(&person, &params).unwrap_err();
    drop(refusing);
    assert_eq!(core.supervisor_retry.dispatch_retries.lost["pane-1"], 2);
    core.loop_set(&person, &params).unwrap();
    assert!(core.supervisor_retry.dispatch_retries.lost.is_empty());
    crate::test_paths::remove_after(core, directory);
}

#[test]
fn a_loop_without_a_limit_ends_after_three_tasks_its_pane_could_not_start_for() {
    let (mut core, directory, _) = core_with_a_pane_to_start_again();
    assert_three_lost_tasks_end_the_loop(&mut core, "worktree_created");
    try_again(&mut core);
    core.advance_task_loops().unwrap();
    assert!(core.agents.agent("pane-1").state.queue.is_empty());

    let person = connect_as(&mut core, Role::HumanLocal, None);
    let close = json!({"paneId":"pane-1","idempotencyKey":"close"});
    assert!(!core.supervisor_retry.dispatch_retries.lost.is_empty());
    core.pane_edit(&person, method::PANE_CLOSE, &close).unwrap();
    assert!(core.supervisor_retry.dispatch_retries.lost.is_empty());
    crate::test_paths::remove_after(core, directory);
}

#[test]
fn a_pane_that_started_leaves_no_failure_behind_when_its_prompt_fails() {
    let (mut core, directory, started) = core_with_a_pane_to_start_again();
    // The prompt names the branch, which this row does not have.
    let row = DispatchCheckpoint {
        stage: "worktree_created".into(),
        branch: None,
        ..opened(Some("pane-1"))
    };
    let store = &mut core.store;
    store
        .record_dispatch_checkpoint(WORKSPACE, "A-1", &row)
        .unwrap();
    try_again(&mut core);
    assert!(super::super::retry::failure(&core, WORKSPACE, "A-1").is_err());

    install_harness(&directory);
    try_again(&mut core);

    assert_eq!(stage(&core, "A-1"), "pane_opened", "the prompt failed");
    assert_eq!(*started.lock().unwrap(), ["/work/task"]);
    super::super::retry::failure(&core, WORKSPACE, "A-1").unwrap();
    crate::test_paths::remove_after(core, directory);
}

#[test]
fn a_task_taken_back_between_two_tries_leaves_nothing_waiting() {
    let (mut core, directory, _) = core_with_a_pane_to_start_again();
    try_again(&mut core);
    assert_eq!(core.supervisor_retry.dispatch_retries.waiting.len(), 1);

    let to_do = json!({"workspaceId":WORKSPACE,"taskId":"A-1","state":"todo","reason":"not now"});
    take_back(&mut core, method::TASK_MOVE, to_do);
    try_again(&mut core);

    assert!(core.supervisor_retry.dispatch_retries.waiting.is_empty());
    crate::test_paths::remove_after(core, directory);
}

#[test]
fn a_repeated_dispatch_still_reports_its_own_error_while_the_poll_rests() {
    let (mut core, directory) = core_with_waiting_dispatch();
    let person = connect_as(&mut core, Role::HumanLocal, None);
    let raw = json!({"workspaceId":WORKSPACE,"taskId":"A-1","idempotencyKey":"same",
        "preset":{"workspaceDefault":false,"harness":"test"}});
    let made = json!({"paneId":"pane-1"});
    core.mutate(&person, method::TASK_DISPATCH, &raw, move |_| {
        Ok((made, Vec::new()))
    })
    .unwrap();

    core.advance_task_dispatches().unwrap();
    crate::tasks::assert_poll_rests_for_retry(&core);

    let refused = core.task_dispatch(&person, &raw).map(drop).unwrap_err();
    assert_eq!(errors::kind(&refused), ErrorKind::InternalError);
    crate::test_paths::remove_after(core, directory);
}
