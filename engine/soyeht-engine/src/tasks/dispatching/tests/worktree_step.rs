//! A dispatch whose worktree cannot be created. Background work runs inline here and the clock is
//! set by hand, so each step is one try.

use super::{
    retry::{
        assert_dispatched_once, assert_failed_tries_end_the_claim,
        assert_three_lost_tasks_end_the_loop, comments, try_again,
    },
    *,
};
use crate::{
    agents::switching::tests::checkpoint,
    offload::SharedPort,
    ports::testing::{FixedClock, Worktrees},
    spawn_retry::MAX_ATTEMPTS,
    tasks::worktree::{CleanOutcome, PreparedWorktree, WorktreePort},
    test_panes::Gate,
};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

const FIRST: &str = "The worktree of this task could not be made: no room";
const LAST: &str = "returned: its worktree could not be made: no room";

/// `A-1` waiting for its worktree, which fails `failures` times. `pane-1`, which holds it, was made
/// for it and never ran.
fn core_waiting_for_a_worktree(
    failures: u32,
) -> (Core, std::path::PathBuf, Arc<Mutex<Vec<String>>>) {
    let (mut core, directory) = core_with_dispatch_waiting_for_a_link();
    core.worktrees = SharedPort::new(Box::new(Worktrees { failures }));
    let reserved = DispatchCheckpoint {
        stage: "reserved".into(),
        worktree_path: None,
        ..opened(Some("pane-1"))
    };
    core.store
        .record_dispatch_checkpoint(WORKSPACE, "A-1", &reserved)
        .unwrap();
    let started = link_starting_supervisor(&mut core);
    (core, directory, started)
}

#[test]
fn closing_a_workspace_with_a_reserved_dispatch_ends_its_checkpoint_cleanly() {
    let (mut core, directory, _) = core_waiting_for_a_worktree(0);
    let person = connect_as(&mut core, Role::HumanLocal, None);
    let close = json!({"workspaceId": WORKSPACE, "idempotencyKey": "close-ws"});
    core.workspace_edit(&person, method::WORKSPACE_CLOSE, &close)
        .unwrap();
    // A dispatch request repeated before the next tick makes no worktree and is no failure.
    let request = super::super::worktree_step::request(&core, WORKSPACE, "A-1");
    assert!(request.unwrap().is_none());

    try_again(&mut core);

    assert_eq!(stage(&core, "A-1"), "prompt_accepted");
    crate::test_paths::remove_after(core, directory);
}

#[test]
fn a_task_whose_worktree_cannot_be_made_goes_back_and_the_pane_made_for_it_closes() {
    let (mut core, directory, started) = core_waiting_for_a_worktree(u32::MAX);

    assert_failed_tries_end_the_claim(&mut core, FIRST, LAST);

    assert!(core.panes["pane-1"].stored.closed);
    assert!(started.lock().unwrap().is_empty(), "and nothing started");
    crate::test_paths::remove_after(core, directory);
}

#[test]
fn a_pane_that_had_the_worktree_fail_for_the_task_it_took_stays_open_without_it() {
    // What tells such a pane from one made for the task: any of a session, a message written in it
    // and a prompt that waits in it.
    let used: [fn(&mut State); 3] = [
        |state| state.session_id = Some("session".into()),
        |state| state.next_message_seq = 1,
        |state| {
            let at = "2026-09-11T00:00:00Z".to_owned();
            let origin = PromptOrigin::Human;
            state
                .enqueue_identified("mine".into(), "hello".into(), origin, at)
                .unwrap();
        },
    ];
    for used in used {
        let (mut core, directory, _) = core_waiting_for_a_worktree(u32::MAX);
        used(&mut core.agents.get_mut("pane-1").unwrap().state);

        assert_failed_tries_end_the_claim(&mut core, FIRST, LAST);

        assert!(!core.panes["pane-1"].stored.closed);
        crate::test_paths::remove_after(core, directory);
    }
}

#[test]
fn a_worktree_that_is_made_at_the_second_try_dispatches_the_task_once() {
    let (mut core, directory, started) = core_waiting_for_a_worktree(1);

    for _ in 0..4 {
        try_again(&mut core);
    }

    assert_dispatched_once(&core, &started);
    crate::test_paths::remove_after(core, directory);
}

/// The request that made the dispatch of `A-1`, repeated: it tries at once and is told the failure.
fn assert_request_is_refused(core: &mut Core) {
    let made = json!({"paneId":"pane-1"});
    let Outcome::Offload(offload) = core
        .continue_dispatch(WORKSPACE, "A-1", made, false)
        .unwrap()
    else {
        panic!("the worktree is made off the lock")
    };
    let refused = offload.run_inline(core).map(drop).unwrap_err();
    assert_eq!(errors::wire(refused).message, "no room");
}

#[test]
fn a_request_repeated_between_two_tries_is_told_the_failure_and_is_not_one_of_them() {
    let (mut core, directory, _) = core_waiting_for_a_worktree(u32::MAX);

    for _ in 0..2 * MAX_ATTEMPTS {
        assert_request_is_refused(&mut core);
    }

    assert_eq!(claimed(&core).owner_pane_id.as_deref(), Some("pane-1"));
    assert_eq!(comments(&core).len(), 1);
    crate::test_paths::remove_after(core, directory);
}

#[test]
fn a_failed_try_is_said_on_the_task_and_is_no_failure_of_its_job() {
    let (mut core, directory, _) = core_waiting_for_a_worktree(1);
    let task = claimed(&core);

    super::super::worktree_step::prepare(&mut core, &task).unwrap();

    assert_eq!(comments(&core).len(), 1);
    crate::test_paths::remove_after(core, directory);
}

#[test]
fn the_last_try_gives_the_task_back_when_a_request_makes_it_and_the_clients_learn_of_it() {
    let (mut core, directory, _) = core_waiting_for_a_worktree(u32::MAX);
    for _ in 1..MAX_ATTEMPTS {
        try_again(&mut core);
    }
    let (connection, mut receiver) = crate::test_panes::handshaken_connection(&mut core);
    let subscribe = json!({"jsonrpc":"2.0","id":"subscribe","method":method::EVENTS_SUBSCRIBE,
        "params":{"since":"0"}});
    core.dispatch(&connection, subscribe).unwrap();
    // What was told before this try is not about it.
    crate::test_panes::notifications(&mut receiver);
    core.clock = Arc::new(FixedClock(core.now_ms() + 60_000));

    assert_request_is_refused(&mut core);

    assert_eq!(claimed(&core).owner_pane_id, None);
    assert!(core.panes["pane-1"].stored.closed);
    let told = crate::test_panes::notifications(&mut receiver);
    let told: Vec<_> = told.iter().map(|(name, _)| name.as_str()).collect();
    for name in [event::TASK_RELEASED, event::TASK_MOVED, event::PANE_CLOSED] {
        assert!(told.contains(&name), "{name}: {told:?}");
    }
    crate::test_paths::remove_after(core, directory);
}

#[test]
fn a_task_whose_pane_cannot_be_closed_yet_goes_back_at_a_later_try() {
    let (mut core, directory, _) = core_waiting_for_a_worktree(u32::MAX);
    core.agents.get_mut("pane-1").unwrap().state.harness_switch = Some(checkpoint(false));
    for _ in 0..MAX_ATTEMPTS {
        try_again(&mut core);
    }
    assert_eq!(claimed(&core).owner_pane_id.as_deref(), Some("pane-1"));
    assert!(!core.panes["pane-1"].stored.closed);

    core.agents.get_mut("pane-1").unwrap().state.harness_switch = None;
    try_again(&mut core);

    assert_eq!(claimed(&core).owner_pane_id, None);
    assert!(core.panes["pane-1"].stored.closed);
    crate::test_paths::remove_after(core, directory);
}

#[test]
fn three_tasks_lost_for_want_of_a_worktree_end_the_loop_of_the_pane_that_took_them() {
    let (mut core, directory, _) = core_waiting_for_a_worktree(u32::MAX);
    core.agents.get_mut("pane-1").unwrap().state.session_id = Some("session".into());
    assert_three_lost_tasks_end_the_loop(&mut core, "reserved");
    crate::test_paths::remove_after(core, directory);
}

struct GatedWorktrees {
    gate: Gate,
    calls: Arc<AtomicUsize>,
}

impl WorktreePort for GatedWorktrees {
    fn prepare(&mut self, _repository: &Path, branch: &str) -> Result<PreparedWorktree> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        self.gate.wait();
        Ok(PreparedWorktree {
            path: "/work/task".into(),
            branch: branch.into(),
        })
    }

    fn prepare_received(&mut self, repository: &Path, branch: &str) -> Result<PreparedWorktree> {
        self.prepare(repository, branch)
    }

    fn locate(&mut self, _repository: &Path, _branch: &str) -> Result<Option<PathBuf>> {
        Ok(None)
    }

    fn clean(
        &mut self,
        _repository: &Path,
        _worktree: &Path,
        _branch: &str,
    ) -> Result<CleanOutcome> {
        Ok(CleanOutcome {
            cleaned: true,
            reason: None,
        })
    }
}

#[test]
fn a_dispatch_request_and_the_tick_share_one_worktree_job_for_the_attempt() {
    for tick_first in [false, true] {
        let (mut core, directory, _) = core_waiting_for_a_worktree(0);
        let (gate, calls) = gated_worktree(&mut core, "worktree");
        let made = json!({"paneId":"pane-1"});

        let offload = if tick_first {
            core.advance_task_dispatches().unwrap();
            gate.wait_for_arrivals(1);
            let Outcome::Offload(offload) = core
                .continue_dispatch(WORKSPACE, "A-1", made.clone(), false)
                .unwrap()
            else {
                panic!("the request waits for the running job")
            };
            offload
        } else {
            let Outcome::Offload(offload) = core
                .continue_dispatch(WORKSPACE, "A-1", made.clone(), false)
                .unwrap()
            else {
                panic!("the worktree is made off the lock")
            };
            gate.wait_for_arrivals(1);
            core.advance_task_dispatches().unwrap();
            offload
        };

        assert_eq!(calls.load(Ordering::SeqCst), 1);
        gate.open();
        let Outcome::Reply(reply) = offload.run_inline(&mut core).unwrap() else {
            panic!("the dispatch replies after the job finishes")
        };
        assert_eq!(reply, made);
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        assert_eq!(stage(&core, "A-1"), "prompt_accepted");
        crate::test_paths::remove_after(core, directory);
    }
}

#[test]
fn a_created_worktree_is_recorded_on_the_task_even_if_cancelled_before_prompt() {
    let (mut core, directory, _) = core_waiting_for_a_worktree(0);
    // No supervisor link: worktree succeeds, pane cannot start yet, then task is cancelled.
    core.ptyd = None;
    try_again(&mut core);

    assert_eq!(stage(&core, "A-1"), "worktree_created");
    let wt = claimed(&core).worktree.expect("worktree recorded on task");
    assert_eq!(wt.path, "/work/task");
    assert_eq!(wt.branch, "task/work");

    take_back(
        &mut core,
        method::TASK_MOVE,
        json!({"workspaceId":WORKSPACE,"taskId":"A-1","state":"todo","reason":"cancel"}),
    );
    assert_eq!(claimed(&core).worktree, Some(wt));
    crate::test_paths::remove_after(core, directory);
}

#[test]
fn a_worktree_finished_after_the_task_was_cancelled_is_still_recorded_on_the_task() {
    let (mut core, directory, started) = core_waiting_for_a_worktree(0);
    let gate = Gate::new("worktree-cancel");
    let calls = Arc::new(AtomicUsize::new(0));
    core.worktrees = SharedPort::new(Box::new(GatedWorktrees {
        gate: gate.clone(),
        calls,
    }));
    core.background = crate::offload::Background::default();

    core.advance_task_dispatches().unwrap();
    gate.wait_for_arrivals(1);
    take_back(
        &mut core,
        method::TASK_MOVE,
        json!({"workspaceId":WORKSPACE,"taskId":"A-1","state":"todo","reason":"cancel"}),
    );
    // Advancing while unowned closes the reserved pane without starting it in the main folder.
    core.advance_task_dispatches().unwrap();
    assert!(core.panes["pane-1"].stored.closed);
    assert!(started.lock().unwrap().is_empty());

    gate.open();
    core.background
        .done_of(&super::super::retry::Step::Worktree.job(&claimed(&core)))
        .unwrap()
        .wait(std::time::Duration::from_secs(5));
    core.apply_background();

    let wt = claimed(&core)
        .worktree
        .expect("worktree recorded despite cancellation");
    assert_eq!(wt.path, "/work/task");
    assert!(started.lock().unwrap().is_empty());
    crate::test_paths::remove_after(core, directory);
}

#[test]
fn a_subfolder_workspace_opens_its_pane_in_that_subfolder_of_the_worktree_when_present() {
    let root = std::env::temp_dir().join(format!("sn-subfolder-{}", uuid::Uuid::new_v4()));
    let repo = root.join("repo");
    let sub = repo.join("site").join("pages");
    let wt = root.join("wt");
    let wt_sub = wt.join("site").join("pages");
    std::fs::create_dir_all(repo.join(".git")).unwrap();
    std::fs::create_dir_all(&sub).unwrap();
    std::fs::create_dir_all(&wt_sub).unwrap();

    let found = super::super::worktree_step::pane_folder(&sub, &wt);
    assert_eq!(
        PathBuf::from(found),
        soyeht_platform::fs::canonicalize(&wt_sub).unwrap()
    );

    std::fs::remove_dir_all(&wt_sub).unwrap();
    let fallback = super::super::worktree_step::pane_folder(&sub, &wt);
    assert_eq!(PathBuf::from(fallback), wt);

    // ignored: temporary test directory cleanup
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn new_workspaces_ws_1_gets_its_own_branch_and_recorded_worktrees_keep_theirs() {
    let mut first = task_fixture(TaskState::Todo);
    first.workspace_id = "3FA2b1c0-9999-4000-8000-000000000001".into();
    first.task_id = "WS-1".into();
    first.worktree = None;

    let mut second = first.clone();
    second.workspace_id = "9bb01234-9999-4000-8000-000000000002".into();

    let first_branch = super::super::reserved_checkpoint("pane-1", &first).branch;
    let second_branch = super::super::reserved_checkpoint("pane-1", &second).branch;
    assert_eq!(first_branch.as_deref(), Some("task/ws-1-3fa2b1c0"));
    assert_eq!(second_branch.as_deref(), Some("task/ws-1-9bb01234"));
    assert_ne!(first_branch, second_branch);

    assert_eq!(worktree::task_branch("---éé", "WS-1"), "task/ws-1");
    assert_eq!(worktree::task_branch("é-A1_b2", "WS-1"), "task/ws-1-a1b2");

    first.worktree = Some(TaskWorktree {
        path: "/work/old".into(),
        branch: "task/ws-1".into(),
    });
    assert_eq!(
        super::super::reserved_checkpoint("pane-1", &first)
            .branch
            .as_deref(),
        Some("task/ws-1")
    );
}

/// The task after its pane was closed while the engine did not know whether git made the folder.
fn taken_back_with(failures: u32) -> Task {
    let (mut core, directory, _) = core_waiting_for_a_worktree(failures);
    take_back(&mut core, method::PANE_CLOSE, json!({"paneId":"pane-1"}));
    try_again(&mut core);
    assert_eq!(stage(&core, "A-1"), "prompt_accepted");
    let task = claimed(&core);
    crate::test_paths::remove_after(core, directory);
    task
}

#[test]
fn a_dispatch_taken_back_before_its_folder_was_recorded_asks_git_for_it_once() {
    assert_eq!(
        taken_back_with(0).worktree,
        Some(TaskWorktree {
            path: "/work/task".into(),
            branch: "task/work".into(),
        })
    );
    assert_eq!(taken_back_with(1).worktree, None, "git did not answer");
}

#[test]
fn dispatching_a_task_whose_worktree_is_detached_refuses_without_creating_another() {
    let (mut core, directory, _) = core_waiting_for_a_worktree(0);
    let detached = directory.join("detached-wt");
    std::fs::create_dir(&detached).unwrap();
    std::fs::write(detached.join(".git"), "gitdir: elsewhere\n").unwrap();
    let calls = Arc::new(AtomicUsize::new(0));
    let gate = Gate::new("detached");
    gate.open();
    core.worktrees = SharedPort::new(Box::new(GatedWorktrees {
        gate,
        calls: Arc::clone(&calls),
    }));
    let mut task = claimed(&core);
    task.worktree = Some(TaskWorktree {
        path: detached.to_string_lossy().into_owned(),
        branch: "task/work".into(),
    });
    let expected = task.version;
    task.version += 1;
    StorePort::mutate(&mut core.store, "test", "seed", "seed-wt", |change| {
        change.replace_task(&task, expected)?;
        Ok((json!({}), Vec::new()))
    })
    .unwrap();

    let wanted = super::super::worktree_step::request(&core, WORKSPACE, "A-1")
        .unwrap()
        .unwrap();
    let result = wanted.prepare();
    assert!(result.is_err(), "detached worktree must refuse dispatch");
    assert_eq!(
        calls.load(Ordering::SeqCst),
        0,
        "must not call prepare and create a second worktree"
    );
    crate::test_paths::remove_after(core, directory);
}

fn gated_worktree(core: &mut Core, name: &'static str) -> (Gate, Arc<AtomicUsize>) {
    let gate = Gate::new(name);
    let calls = Arc::new(AtomicUsize::new(0));
    core.worktrees = SharedPort::new(Box::new(GatedWorktrees {
        gate: gate.clone(),
        calls: Arc::clone(&calls),
    }));
    core.background = crate::offload::Background::default();
    (gate, calls)
}

#[test]
fn continue_dispatch_replies_with_current_task_after_worktree_or_take_back() {
    for cancelled in [false, true] {
        let (mut core, directory, _) = core_waiting_for_a_worktree(0);
        let (gate, _) = gated_worktree(&mut core, "reply-freshness");
        let stale = claimed(&core);
        assert_eq!(stale.worktree, None);
        let made = json!({"task": stale, "paneId": "pane-1", "attempt": 1, "resumed": false});

        let Outcome::Offload(offload) = core
            .continue_dispatch(WORKSPACE, "A-1", made, false)
            .unwrap()
        else {
            panic!("the worktree is made off the lock")
        };
        gate.wait_for_arrivals(1);
        if cancelled {
            let move_back = json!({"workspaceId": WORKSPACE, "taskId": "A-1",
                "state": "todo", "reason": "cancel"});
            take_back(&mut core, method::TASK_MOVE, move_back);
        }
        gate.open();
        let Outcome::Reply(reply) = offload.run_inline(&mut core).unwrap() else {
            panic!("the dispatch replies after the job finishes")
        };

        let replied: Task = serde_json::from_value(reply["task"].clone()).unwrap();
        let current = claimed(&core);
        assert_eq!(replied, current);
        assert!(replied.version > stale.version);
        if cancelled {
            assert_eq!(replied.state, TaskState::Todo);
            assert_eq!(replied.owner_pane_id, None);
        } else {
            assert!(replied.worktree.is_some());
            assert!(replied.executor.is_some());
        }
        crate::test_paths::remove_after(core, directory);
    }
}

#[test]
fn transient_worktree_failure_still_notifies_clients_of_the_reserved_in_progress_task() {
    let (mut core, directory) = core_with_workspace(WORKSPACE);
    super::retry::install_harness(&directory);
    core.worktrees = SharedPort::new(Box::new(Worktrees { failures: 1 }));
    StorePort::mutate(&mut core.store, "test", "seed-todo", "seed", |change| {
        let mut task = task_fixture(TaskState::Todo);
        task.workspace_id = WORKSPACE.into();
        task.task_id = "A-1".into();
        task.owner_pane_id = None;
        change.insert_task(&task)?;
        Ok((json!({}), Vec::new()))
    })
    .unwrap();
    let person = connect_as(&mut core, Role::HumanLocal, None);
    let since = core.store.replay(0).unwrap().0;
    let raw = json!({"workspaceId": WORKSPACE, "taskId": "A-1", "idempotencyKey": "k-fail",
        "preset": {"workspaceDefault": false, "harness": "test"}});

    let Outcome::Offload(dispatch) = core.task_dispatch(&person, &raw).unwrap() else {
        panic!("expected dispatch offload")
    };
    assert!(dispatch.run_inline(&mut core).is_err());

    let task = claimed(&core);
    assert_eq!(task.state, TaskState::InProgress);
    assert!(task.owner_pane_id.is_some());
    let (_, events) = core.store.replay(since).unwrap();
    let names: Vec<_> = events.iter().map(|ev| ev.method.as_str()).collect();
    assert!(names.contains(&event::TASK_UPDATED), "{names:?}");
    assert!(names.contains(&event::TASK_PHRASE_CHANGED), "{names:?}");
    crate::test_paths::remove_after(core, directory);
}

fn run_create_outcome(core: &mut Core, outcome: Result<Outcome>) -> Result<Value> {
    let mut current = outcome?;
    while let Outcome::Offload(offload) = current {
        current = offload.run_inline(core)?;
    }
    let Outcome::Reply(reply) = current else {
        unreachable!()
    };
    Ok(reply)
}

#[test]
fn create_and_dispatch_surfaces_post_commit_failure_as_comment_and_blocks_missing_harness() {
    let (mut core, directory) = core_with_workspace(WORKSPACE);
    core.worktrees = SharedPort::new(Box::new(Worktrees { failures: 1 }));
    let person = connect_as(&mut core, Role::HumanLocal, None);
    let make = |key: &str| {
        json!({
            "workspaceId": WORKSPACE, "title": "Build", "mustNotChange": "Keep",
            "executor": {"workspaceDefault": false, "harness": "test"},
            "createWorktree": true, "dispatch": true, "idempotencyKey": key
        })
    };

    // Harness preparation fails before the task is stored: error, no task left behind.
    let missing = core.task_author(&person, method::TASK_CREATE, &make("k-miss"));
    let err = run_create_outcome(&mut core, missing).unwrap_err();
    assert_eq!(
        errors::kind(&err),
        soyeht_protocol::ErrorKind::HarnessUnavailable
    );
    assert!(
        core.store
            .list_tasks(WORKSPACE, None, 10, 0)
            .unwrap()
            .is_empty()
    );

    // Once stored, a worktree failure replies with the pane of the dispatch and comments on the task.
    super::retry::install_harness(&directory);
    let created = core.task_author(&person, method::TASK_CREATE, &make("k-wt"));
    let reply = run_create_outcome(&mut core, created).unwrap();
    assert_eq!(reply["task"]["taskId"], "WS-1");
    // The dispatch began, and goes on in the pane it has.
    assert!(reply["paneId"].is_string(), "{reply}");
    assert_eq!(reply["paneId"], reply["task"]["ownerPaneId"]);
    let notes = core
        .store
        .task_comments(WORKSPACE, "WS-1", None, 10)
        .unwrap();
    assert_eq!(notes.len(), 1);
    assert_eq!(notes[0].author, "system");
    assert!(notes[0].text.starts_with(FIRST), "{notes:?}");
    crate::test_paths::remove_after(core, directory);
}

fn create_direct(core: &mut Core, person: &str, key: &str, dispatch: bool) -> Value {
    let req = json!({
        "workspaceId": WORKSPACE, "title": format!("Direct {key}"),
        "mustNotChange": "Keep", "createWorktree": false, "dispatch": dispatch,
        "executor": {"workspaceDefault": false, "harness": "test"},
        "idempotencyKey": key
    });
    let res = core.task_author(person, method::TASK_CREATE, &req);
    run_create_outcome(core, res).unwrap()
}

fn dispatch_direct(core: &mut Core, person: &str, task_id: &str, key: &str) -> Value {
    let req = json!({
        "workspaceId": WORKSPACE, "taskId": task_id, "idempotencyKey": key,
        "preset": {"workspaceDefault": false, "harness": "test"}
    });
    let dispatched = core.task_dispatch(person, &req);
    run_create_outcome(core, dispatched).unwrap()
}

#[test]
fn in_workspace_task_skips_worktree_for_create_dispatch_next_restart_and_clean() {
    let (mut core, directory) = core_with_workspace(WORKSPACE);
    super::retry::install_harness(&directory);
    // Any worktree call would fail immediately.
    core.worktrees = SharedPort::new(Box::new(Worktrees { failures: u32::MAX }));
    let started = link_starting_supervisor(&mut core);
    let person = connect_as(&mut core, Role::HumanLocal, None);
    let ws_path = directory.to_string_lossy().into_owned();

    // 1. At creation.
    let created = create_direct(&mut core, &person, "c1", true);
    let t1 = created["task"]["taskId"].as_str().unwrap().to_owned();
    let p1 = created["paneId"].as_str().unwrap().to_owned();
    assert_eq!(created["task"]["inWorkspace"], true);
    assert!(created["task"]["worktree"].is_null());
    assert_eq!(core.panes[&p1].stored.pane.cwd, ws_path);

    // 2. By the person.
    let t2 = create_direct(&mut core, &person, "c2", false)["task"]["taskId"]
        .as_str()
        .unwrap()
        .to_owned();
    let d2 = dispatch_direct(&mut core, &person, &t2, "d2");
    assert!(d2["task"]["worktree"].is_null());
    assert_eq!(
        core.panes[d2["paneId"].as_str().unwrap()].stored.pane.cwd,
        ws_path
    );

    // 3. By task_next.
    let t3 = create_direct(&mut core, &person, "c3", false)["task"]["taskId"]
        .as_str()
        .unwrap()
        .to_owned();
    insert_agent_pane(&mut core, &directory, "worker-1", WORKSPACE);
    {
        let st = &mut core.agents.get_mut("worker-1").unwrap().state;
        st.session_id = Some("s1".into());
        st.active = Some(soyeht_protocol::PromptItem {
            prompt_id: "turn".into(),
            text: "next".into(),
            origin: PromptOrigin::Automatic,
            status: soyeht_protocol::PromptStatus::Active,
            queued_at: "now".into(),
            generation: Some(1),
            attachments: None,
            agent_message: None,
        });
    }
    let agent = connect_as(&mut core, Role::Agent, Some("worker-1"));
    let bound = core.clients.get_mut(&agent).unwrap().actor.as_mut();
    bound.unwrap().pane_id = Some("worker-1".into());
    let next_req = json!({
        "workspaceId": WORKSPACE, "paneId": "worker-1",
        "sessionGeneration": core.panes["worker-1"].stored.pane.generation,
        "idempotencyKey": "n3"
    });
    assert_eq!(
        core.task_next(&agent, &next_req).unwrap()["task"]["taskId"],
        t3
    );
    assert_eq!(stage(&core, &t3), "worktree_created");
    core.agents.get_mut("worker-1").unwrap().state.active = None;
    core.panes.get_mut("worker-1").unwrap().stored.pane.state = PaneState::Idle;
    core.agents.get_mut("worker-1").unwrap().state.phase = crate::agents::state::Phase::Ready;
    advance_twice(&mut core);
    assert_eq!(stage(&core, &t3), "prompt_accepted");
    assert_eq!(
        core.store.task(WORKSPACE, &t3).unwrap().unwrap().worktree,
        None
    );
    assert_eq!(core.panes["worker-1"].stored.pane.cwd, ws_path);

    // 4. After a restart (fresh Core on the same store).
    let t4 = create_direct(&mut core, &person, "c4", false)["task"]["taskId"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(*started.lock().unwrap(), vec![ws_path.clone(); 3]);
    drop(core);
    let mut restarted = Core::open(&directory).unwrap();
    restarted.background = crate::offload::Background::inline();
    restarted.worktrees = SharedPort::new(Box::new(Worktrees { failures: u32::MAX }));
    let started2 = link_starting_supervisor(&mut restarted);
    let person2 = connect_as(&mut restarted, Role::HumanLocal, None);
    let d4 = dispatch_direct(&mut restarted, &person2, &t4, "d4");
    assert!(d4["task"]["worktree"].is_null());
    assert_eq!(*started2.lock().unwrap(), vec![ws_path]);

    // Cleanup never touches the workspace folder because task.worktree stayed empty.
    let cancel = json!({
        "workspaceId": WORKSPACE, "taskId": t1, "state": "cancelled",
        "reason": "done", "idempotencyKey": "cancel-1"
    });
    restarted
        .task_author(&person2, method::TASK_MOVE, &cancel)
        .unwrap();
    let close = json!({"paneId": p1, "idempotencyKey": "close-1"});
    restarted
        .pane_edit(&person2, method::PANE_CLOSE, &close)
        .unwrap();
    let clean_req = json!({"workspaceId": WORKSPACE, "taskId": t1, "idempotencyKey": "clean-1"});
    let Outcome::Reply(cleaned) = restarted.task_worktree_clean(&person2, &clean_req).unwrap()
    else {
        panic!("expected synchronous refusal for task with no worktree")
    };
    assert_eq!(cleaned["cleaned"], false);
    assert_eq!(cleaned["reason"], "Task has no worktree");
    assert!(directory.exists());
    crate::test_paths::remove_after(restarted, directory);
}
