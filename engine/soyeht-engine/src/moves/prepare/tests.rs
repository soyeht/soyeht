//! The fence of a pane that has no process, and what its release leaves: an agent that starts, or a
//! pane that says why it did not. The fence stops an agent the same way with a process or without.

use super::*;
use crate::{
    core::Registry,
    ports::testing::FixedClock,
    supervisor_handle::Supervisor,
    test_panes::{Answering, Spawning, core_with_agent},
};
use soyeht_protocol::PaneState;
use soyeht_ptyd::{
    wire::{Request, Response},
    wire_kind,
};
use std::{path::PathBuf, sync::Arc};

const AGENT: &str = "agent";

/// A core whose agent has no process, because its start is pending or failed, fenced by the move
/// `row`. The supervisor fails the next spawns with `failures`.
fn fenced(failures: &[&'static str]) -> (Core, PathBuf, MoveRow) {
    let (mut core, directory) = core_with_agent(failures);
    let stored = &mut core.panes.get_mut(AGENT).unwrap().stored;
    (stored.instance_id, stored.supervisor_id) = (None, None);
    let row = MoveRow {
        move_id: "move".into(),
        side: MoveSide::Source,
        state: MoveState::Preparing,
        pane_id: Some(AGENT.into()),
        workspace_id: Some("workspace".into()),
        peer: MovePeer {
            engine_id: "other".into(),
            name: "Studio".into(),
        },
        reason: None,
        branch: None,
        repository: None,
        worktree: None,
        head: None,
        manifest: None,
        commit_seq: None,
        committed_unix: None,
        created_unix: 0,
        updated_unix: 0,
    };
    let fence = fence_of(&row, Vec::new(), None, json!({})).unwrap();
    core.fence_agent(AGENT, fence).unwrap();
    assert_eq!(shown(&core), (PaneState::Dead, "Moving to Studio"));
    // The tick after the fence: whatever start was owed is forgotten.
    core.advance_spawn_retries().unwrap();
    assert!(!runs(&core));
    (core, directory, row)
}

fn release(core: &mut Core, row: MoveRow) {
    commit::release(core, row, "cancelled", None, json!({})).unwrap();
}

/// What the pane says of its agent.
fn shown(core: &Core) -> (PaneState, &str) {
    let pane = &core.panes[AGENT].stored.pane;
    (pane.state.clone(), pane.phrase.as_str())
}

fn runs(core: &Core) -> bool {
    core.panes[AGENT].stored.instance_id.is_some()
        && core.agents.agent(AGENT).state.phase == Phase::Initializing
}

/// Lets the retries of a failed start come due `times` times.
fn wait_for_retries(core: &mut Core, times: i64) {
    for _ in 0..times {
        core.clock = Arc::new(FixedClock(core.now_ms() + 10_000));
        core.advance_spawn_retries().unwrap();
    }
}

/// The supervisor answers again, with no process of its own, and the engine reconciles its panes.
fn link_again(core: &mut Core) {
    let mut starts = Spawning {
        failures: Default::default(),
        spawns: 0,
        close_failure: None,
    };
    let supervisor = Supervisor::new(Box::new(Answering(move |request| match request {
        Request::PendingInputs => Ok(Response::InputReceipts(Vec::new())),
        Request::List => Ok(Response::Instances(Vec::new())),
        request => crate::ports::SupervisorPort::request(&mut starts, request),
    })));
    let registry = Registry::read(&supervisor).unwrap();
    core.adopt_registry(supervisor, registry).unwrap();
}

#[test]
fn a_released_pane_that_had_no_process_starts_its_agent() {
    let (mut core, directory, row) = fenced(&[]);
    release(&mut core, row);
    assert!(runs(&core));
    crate::test_paths::remove_after(core, directory);
}

#[test]
fn a_start_that_fails_after_the_release_is_tried_again() {
    let (mut core, directory, row) = fenced(&[wire_kind::SPAWN_FAILED]);
    release(&mut core, row);
    assert!(!runs(&core));
    wait_for_retries(&mut core, 1);
    assert!(runs(&core));
    crate::test_paths::remove_after(core, directory);
}

/// Whether the supervisor refuses the start or fails it until the tries are used up, the person is
/// told: the pane says why, and it is in the attention list.
#[test]
fn a_start_that_never_succeeds_after_the_release_ends_in_the_attention_list() {
    for failures in [
        &[wire_kind::SPAWN_REFUSED][..],
        &[wire_kind::SPAWN_FAILED; 5],
    ] {
        let (mut core, directory, row) = fenced(failures);
        release(&mut core, row);
        wait_for_retries(&mut core, 5);
        let (state, phrase) = shown(&core);
        assert_eq!(state, PaneState::Dead);
        let attention = soyeht_store::agents::attention(&core.store, "workspace").unwrap();
        let [item] = &attention[..] else {
            panic!("{attention:?}, and the pane says {phrase:?}");
        };
        assert_eq!(item.message, format!("Agent stopped: {phrase}"));
        assert!(!phrase.contains("Moving"), "{phrase}");
        crate::test_paths::remove_after(core, directory);
    }
}

#[test]
fn a_release_while_the_supervisor_is_away_starts_the_agent_when_it_is_back() {
    for restarted in [false, true] {
        let (mut core, directory, row) = fenced(&[]);
        core.lose_supervisor_link();
        release(&mut core, row);
        assert!(!runs(&core));
        if restarted {
            drop(core);
            core = Core::open(&directory).unwrap();
            core.background = crate::offload::Background::inline();
        }
        link_again(&mut core);
        assert!(runs(&core), "restarted: {restarted}, {:?}", shown(&core));
        crate::test_paths::remove_after(core, directory);
    }
}

/// The release is one commit and the start comes after it: an engine that ends between the two
/// finds, in its store, an agent to start.
#[test]
fn an_engine_that_ends_right_after_the_release_starts_the_agent_when_it_is_back() {
    let (mut core, directory, mut row) = fenced(&[]);
    row.state = MoveState::Released;
    write(&mut core, &row, false, None, json!({})).unwrap();
    drop(core);
    let mut core = Core::open(&directory).unwrap();
    core.background = crate::offload::Background::inline();
    link_again(&mut core);
    assert!(runs(&core), "{:?}", shown(&core));
    crate::test_paths::remove_after(core, directory);
}
