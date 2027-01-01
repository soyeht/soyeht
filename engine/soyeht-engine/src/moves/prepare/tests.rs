//! The fence of a pane that has no process, and what its release leaves: an agent that starts, or a
//! pane that says why it did not. The fence stops an agent the same way with a process or without.

use super::*;
use crate::{
    core::Registry,
    ports::testing::FixedClock,
    spawn_retry::MAX_ATTEMPTS,
    supervisor_handle::Supervisor,
    test_panes::{Answering, Spawning, core_with_agent, handshaken_connection},
};
use soyeht_ptyd::{
    wire::{Instance, ProcessKind, Request, Response, Spawn},
    wire_kind,
};
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

const AGENT: &str = "agent";

/// A core whose agent has no process, because its start is pending or failed. The supervisor fails
/// the next spawns with `failures`.
fn without_process(failures: &[&'static str]) -> (Core, PathBuf) {
    let (mut core, directory) = core_with_agent(failures);
    let stored = &mut core.panes.get_mut(AGENT).unwrap().stored;
    (stored.instance_id, stored.supervisor_id) = (None, None);
    (core, directory)
}

/// Fences the agent by a move, which is returned.
fn fence(core: &mut Core) -> MoveRow {
    let peer = MovePeer {
        engine_id: "other".into(),
        name: "Studio".into(),
    };
    let row = source_row(core, "move", AGENT, peer).unwrap();
    let fence = fence_of(&row, Vec::new(), None, json!({})).unwrap();
    core.fence_agent(AGENT, fence).unwrap();
    row
}

/// [`without_process`], fenced by a move.
fn fenced(failures: &[&'static str]) -> (Core, PathBuf, MoveRow) {
    let (mut core, directory) = without_process(failures);
    let row = fence(&mut core);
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

fn attention(core: &Core) -> Vec<soyeht_protocol::AttentionItem> {
    soyeht_store::agents::attention(&core.store, "workspace").unwrap()
}

/// The engine ends right after the commit that releases `row`, and another opens its store.
fn end_after_release(mut core: Core, directory: &Path, mut row: MoveRow) -> Core {
    row.state = MoveState::Released;
    write(&mut core, &row, false, None, json!({})).unwrap();
    drop(core);
    let mut core = Core::open(directory).unwrap();
    core.background = crate::offload::Background::inline();
    core
}

/// The supervisor answers again, with no process of its own, and the engine reconciles its panes.
fn link_again(core: &mut Core) {
    link_with(core, Vec::new());
}

/// The process `id` the supervisor runs under the key the pane was created with.
fn alive(id: &str) -> Instance {
    Instance {
        instance_id: id.into(),
        supervisor_id: "answering".into(),
        spawn: Spawn {
            kind: ProcessKind::PipesAcp,
            ..crate::test_panes::pty_spawn("key")
        },
        pid: 7,
        closed: false,
        exit_code: None,
    }
}

/// The supervisor answers again and runs `processes`; the engine reconciles its panes. Returns
/// what the supervisor is then asked to close and to start, in order.
fn link_with(core: &mut Core, processes: Vec<Instance>) -> Arc<Mutex<Vec<String>>> {
    let asked = Arc::new(Mutex::new(Vec::new()));
    let log = asked.clone();
    let mut starts = Spawning {
        failures: Default::default(),
        spawns: 0,
        close_failure: None,
    };
    let supervisor = Supervisor::new(Box::new(Answering(move |request| match request {
        Request::PendingInputs => Ok(Response::InputReceipts(Vec::new())),
        Request::List => Ok(Response::Instances(processes.clone())),
        request => {
            match &request {
                Request::Close { instance_id } => log.lock().unwrap().push(instance_id.clone()),
                Request::Spawn(_) => log.lock().unwrap().push("start".into()),
                _ => {}
            }
            crate::ports::SupervisorPort::request(&mut starts, request)
        }
    })));
    let registry = Registry::read(&supervisor).unwrap();
    core.adopt_registry(supervisor, registry).unwrap();
    asked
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
        &[wire_kind::SPAWN_FAILED; MAX_ATTEMPTS as usize],
    ] {
        let (mut core, directory, row) = fenced(failures);
        release(&mut core, row);
        wait_for_retries(&mut core, MAX_ATTEMPTS.into());
        let (state, phrase) = shown(&core);
        assert_eq!(state, PaneState::Dead);
        let attention = attention(&core);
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
    let (core, directory, row) = fenced(&[]);
    let mut core = end_after_release(core, &directory, row);
    link_again(&mut core);
    assert!(runs(&core), "{:?}", shown(&core));
    crate::test_paths::remove_after(core, directory);
}

/// The same with the process the fence stopped still running, whether the fence could ask for its
/// close or the supervisor was away: it is closed, not taken for the agent's, and the agent starts
/// in another one after it.
#[test]
fn an_engine_that_ends_right_after_the_release_leaves_the_process_the_fence_stopped() {
    for away in [false, true] {
        let (mut core, directory) = core_with_agent(&[]);
        core.panes.get_mut(AGENT).unwrap().stored.supervisor_id = Some("answering".into());
        core.link_supervisor(Box::new(Answering(|_| Ok(Response::Ok))));
        if away {
            core.lose_supervisor_link();
        }
        let row = fence(&mut core);
        let mut core = end_after_release(core, &directory, row);
        let asked = link_with(&mut core, vec![alive("instance-0")]);
        assert!(runs(&core), "away: {away}, {:?}", shown(&core));
        let stored = &core.panes[AGENT].stored;
        assert_eq!(stored.instance_id.as_deref(), Some("instance-1"));
        let asked = asked.lock().unwrap();
        let start = asked.iter().position(|asked| asked == "start").unwrap();
        assert!(asked[..start].contains(&"instance-0".into()), "{asked:?}");
        assert!(attention(&core).is_empty());
        crate::test_paths::remove_after(core, directory);
    }
}

/// A process the store does not name is the one the release started before the engine ended: it is
/// the agent's, and is not closed.
#[test]
fn a_process_started_after_the_release_is_kept_when_the_engine_ends_before_recording_it() {
    let (core, directory, row) = fenced(&[]);
    let mut core = end_after_release(core, &directory, row);
    let asked = link_with(&mut core, vec![alive("instance-9")]);
    assert!(runs(&core), "{:?}", shown(&core));
    let stored = &core.panes[AGENT].stored;
    assert_eq!(stored.instance_id.as_deref(), Some("instance-9"));
    assert!(asked.lock().unwrap().is_empty());
    crate::test_paths::remove_after(core, directory);
}

/// An agent whose start was given up is in the attention list before the move. The release starts
/// it, and the item stays, as after any start that follows a stop: the next prompt takes it away.
#[test]
fn a_release_starts_an_agent_that_had_stopped_and_leaves_its_attention_item() {
    let (mut core, directory) = without_process(&[wire_kind::SPAWN_REFUSED]);
    let begun = core.spawn(AGENT);
    core.spawn_begun(AGENT, begun);
    let stopped = attention(&core);
    assert_eq!(stopped.len(), 1, "{:?}", shown(&core));
    let row = fence(&mut core);
    release(&mut core, row);
    assert!(runs(&core), "{:?}", shown(&core));
    assert_eq!(attention(&core), stopped);
    crate::test_paths::remove_after(core, directory);
}

#[test]
fn a_prepared_move_records_the_folder_it_captures() {
    let (mut core, directory) = core_with_agent(&[]);
    core.background = crate::offload::Background::inline();
    let cwd = core.panes[AGENT].stored.pane.cwd.clone();
    let (connection, _messages) = handshaken_connection(&mut core);
    let request = json!({"jsonrpc":"2.0","id":"ask","method":method::MOVE_PREPARE,
        "params":{"moveId":"move","paneId":AGENT,"idempotencyKey":"prepare",
            "peer":{"engineId":"other","name":"Studio"}}});
    core.dispatch(&connection, request).unwrap();
    let row = moves::get(&core.store, "move").unwrap().unwrap();
    assert_eq!(row.repository, Some(cwd));
    crate::test_paths::remove_after(core, directory);
}

/// A source's row names the person's own folder, which the end of a move removes nothing from.
#[test]
fn a_sources_row_gives_no_worktree_and_no_folder_to_remove() {
    let (core, directory) = core_with_agent(&[]);
    let peer = MovePeer {
        engine_id: "other".into(),
        name: "Studio".into(),
    };
    let mut row = row_of_a_test(&core, "move", AGENT, peer).unwrap();
    row.branch = Some("main".into());
    for workspace in [row.workspace_id.clone(), None] {
        row.workspace_id = workspace;
        assert!(row.repository.is_some());
        assert!(crate::moves::clean::of(&row).is_none());
        assert_eq!(crate::moves::clone::abandoned(&row), None);
    }
    crate::test_paths::remove_after(core, directory);
}

#[test]
fn pack_removes_the_move_folder_when_packing_is_refused_or_fails() {
    let directory = std::env::temp_dir().join(format!("sn-pack-clean-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&directory).unwrap();
    let job = Job {
        data: directory.clone(),
        folder: directory.clone(),
        move_id: "move-pack-clean".into(),
        transcript: b"{}".to_vec(),
        pane: MovePaneSpec {
            name: "Agent".into(),
            harness: "harness".into(),
            model: None,
            effort: None,
            mode: None,
        },
        harness_version: "1".into(),
        harness_fingerprint: "fp".into(),
        native: None,
        source_name: "Studio".into(),
        at: "2026-01-01T00:00:00Z".into(),
        delay: std::time::Duration::ZERO,
    };
    let packed = pack(job);
    assert!(!matches!(packed, Ok(Packed::Ready(_))));
    assert!(!artifacts::directory(&directory, "move-pack-clean").exists());
    std::fs::remove_dir_all(&directory).unwrap();
}
