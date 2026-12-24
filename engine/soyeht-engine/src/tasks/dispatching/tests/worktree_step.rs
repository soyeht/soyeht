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
    agents::state::HarnessSwitchCheckpoint,
    offload::SharedPort,
    ports::testing::FixedClock,
    spawn_retry::MAX_ATTEMPTS,
    tasks::worktree::{CleanOutcome, PreparedWorktree, WorktreePort},
};

const FIRST: &str = "The worktree of this task could not be made: no room";
const LAST: &str = "returned: its worktree could not be made: no room";

/// Fails the first `failures` times it has to make a worktree.
struct Port {
    failures: u32,
}

impl WorktreePort for Port {
    fn prepare(&mut self, _: &Path, branch: &str) -> Result<PreparedWorktree> {
        if self.failures > 0 {
            self.failures -= 1;
            return Err(errors::worktree_unavailable("no room"));
        }
        Ok(PreparedWorktree {
            path: "/work/task".into(),
            branch: branch.into(),
        })
    }

    fn prepare_received(&mut self, _: &Path, _: &str) -> Result<PreparedWorktree> {
        unreachable!("a dispatch receives nothing")
    }

    fn locate(&mut self, _: &Path, _: &str) -> Result<Option<PathBuf>> {
        unreachable!("a dispatch does not ask")
    }

    fn clean(&mut self, _: &Path, _: &Path, _: &str) -> Result<CleanOutcome> {
        unreachable!("a dispatch cleans nothing")
    }
}

/// `A-1` waiting for its worktree, which fails `failures` times. `pane-1`, which holds it, was made
/// for it and never ran.
fn core_waiting_for_a_worktree(
    failures: u32,
) -> (Core, std::path::PathBuf, Arc<Mutex<Vec<String>>>) {
    let (mut core, directory) = core_with_dispatch_waiting_for_a_link();
    core.worktrees = SharedPort::new(Box::new(Port { failures }));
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
    let Outcome::Offload(offload) = core.continue_dispatch(WORKSPACE, "A-1", made).unwrap() else {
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
    let switch = HarnessSwitchCheckpoint {
        user: crate::agents::pending::UserOperation {
            scope: "person".into(),
            key: "switch".into(),
        },
        from_harness: "test".into(),
        to_harness: "other".into(),
        to_name: "Other".into(),
        candidate_instance_key: "candidate".into(),
        previous_queue_paused: false,
        model: None,
        effort: None,
    };
    core.agents.get_mut("pane-1").unwrap().state.harness_switch = Some(switch);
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
