//! The source rows of a commit that no read is under way for, set up in the store as a result the
//! engine could not apply leaves them, and the commits whose read cannot start.

use super::*;
use crate::{
    offload::Background,
    ports::testing::FixedClock,
    test_panes::{core_with_agent, handshaken_connection},
};
use soyeht_protocol::{MovePeer, frame::Frame};
use soyeht_store::test_support::DatabaseProbe;
use std::sync::Arc;

const MOVE: &str = "move";

/// A core with a move of its agent pane in `state`, holding what a packing leaves on the row.
fn moving(state: MoveState) -> (Core, PathBuf, MoveRow) {
    let (mut core, directory) = core_with_agent(&[]);
    let peer = MovePeer {
        engine_id: "other".into(),
        name: "Studio".into(),
    };
    let row = MoveRow {
        state,
        branch: Some("main".into()),
        head: Some("0".repeat(40)),
        ..prepare::row_of_a_test(&core, MOVE, "agent", peer).unwrap()
    };
    write(&mut core, &row);
    (core, directory, row)
}

fn write(core: &mut Core, row: &MoveRow) {
    prepare::write(core, row, false, None, json!({})).unwrap();
}

/// What the store and the pane say of the move.
fn said(core: &Core) -> (MoveState, Option<String>) {
    let row = moves::get(&core.store, MOVE).unwrap().unwrap();
    let pane = &core.panes["agent"].stored.pane;
    let shown = pane.r#move.as_ref().map(|held| held.state.clone());
    assert_eq!(shown, (!row.is_final()).then(|| row.state.clone()));
    (row.state, row.reason)
}

fn ask(core: &mut Core, connection: &str, method: &str, params: Value) -> Result<Value> {
    let request = json!({"jsonrpc":"2.0","id":"ask","method":method,"params":params});
    match core.dispatch(connection, request)? {
        Outcome::Reply(value) => Ok(value),
        _ => panic!("{method} did not answer at once"),
    }
}

fn cancel_of(core: &mut Core, connection: &str) -> Result<Value> {
    let params = json!({"moveId":MOVE,"idempotencyKey":"cancel"});
    ask(core, connection, method::MOVE_CANCEL, params)
}

fn commit_of(core: &mut Core, connection: &str) -> Result<Value> {
    let params = json!({"moveId":MOVE,"idempotencyKey":"commit"});
    ask(core, connection, method::MOVE_COMMIT, params)
}

fn status_of(core: &mut Core, connection: &str) -> Value {
    let params = json!({"moveId":MOVE});
    ask(core, connection, method::MOVE_STATUS, params).unwrap()["moves"][0].clone()
}

fn prepared_again() -> (MoveState, Option<String>) {
    (MoveState::Prepared, Some("commit_failed".into()))
}

/// The `move.state` of the pane and the `state` of the move, as one snapshot says both.
fn snapshot_of(core: &mut Core, connection: &str) -> [Value; 2] {
    let request = json!({"jsonrpc":"2.0","id":"ask","method":method::STATE_SNAPSHOT,"params":{}});
    let Outcome::Snapshot { parts, .. } = core.dispatch(connection, request).unwrap() else {
        panic!("state.snapshot gave no parts")
    };
    let items: Vec<(Value, Value)> = parts
        .iter()
        .flat_map(|part| {
            let Frame::Json(bytes) = part else {
                panic!("a part of the snapshot is not JSON")
            };
            let params = serde_json::from_slice::<Value>(bytes).unwrap()["params"].take();
            let section = params["section"].clone();
            let data = params["data"].as_array().unwrap().clone();
            data.into_iter().map(move |item| (section.clone(), item))
        })
        .collect();
    let first = |section: &str| &items.iter().find(|(name, _)| name == section).unwrap().1;
    [
        first("panes")["move"]["state"].clone(),
        first("moves")["state"].clone(),
    ]
}

fn cursor(core: &mut Core) -> u64 {
    core.store.snapshot().unwrap().cursor
}

#[test]
fn a_read_of_a_row_with_no_read_says_what_is_stored_and_publishes_nothing() {
    let (mut core, directory, _) = moving(MoveState::Committing);
    let (connection, _receiver) = handshaken_connection(&mut core);
    let before = cursor(&mut core);
    assert_eq!(
        snapshot_of(&mut core, &connection),
        [json!("committing"), json!("committing")]
    );
    assert_eq!(status_of(&mut core, &connection)["state"], "committing");
    assert_eq!(cursor(&mut core), before, "a read published an event");
    assert_eq!(said(&core), (MoveState::Committing, None));
    crate::test_paths::remove_after(core, directory);
}

#[test]
fn the_tick_gives_a_row_with_no_read_back_and_it_can_be_cancelled() {
    let (mut core, directory, _) = moving(MoveState::Committing);
    let (connection, _receiver) = handshaken_connection(&mut core);
    crate::moves::advance(&mut core).unwrap();
    assert_eq!(said(&core), prepared_again());
    assert_eq!(
        snapshot_of(&mut core, &connection),
        [json!("prepared"), json!("prepared")]
    );
    let listed = status_of(&mut core, &connection);
    assert_eq!(listed["state"], "prepared", "{listed}");
    assert_eq!(listed["reason"], "commit_failed", "{listed}");
    assert_eq!(said(&core), prepared_again());
    let cancelled = cancel_of(&mut core, &connection).unwrap();
    assert_eq!(cancelled["state"], "released");
    assert_eq!(said(&core).0, MoveState::Released);
    crate::test_paths::remove_after(core, directory);
}

#[test]
fn a_cancel_releases_a_row_with_no_read_without_anything_looking_first() {
    let (mut core, directory, _) = moving(MoveState::Committing);
    let (connection, _receiver) = handshaken_connection(&mut core);
    let cancelled = cancel_of(&mut core, &connection).unwrap();
    assert_eq!(cancelled["state"], "released");
    crate::test_paths::remove_after(core, directory);
}

#[test]
fn a_commit_of_a_row_with_no_read_starts_one() {
    let (mut core, directory, _) = moving(MoveState::Committing);
    let (connection, _receiver) = handshaken_connection(&mut core);
    let answer = commit_of(&mut core, &connection).unwrap();
    assert_eq!(answer["state"], "committing");
    // The read ran in the caller, found no repository in the folder and said so.
    assert_eq!(said(&core), prepared_again());
    crate::test_paths::remove_after(core, directory);
}

#[test]
fn a_give_back_the_store_refuses_is_tried_again_later_and_less_often() {
    let (mut core, directory, _) = moving(MoveState::Committing);
    let store = DatabaseProbe::open(&directory).unwrap();
    store.refuse_move_writes(true).unwrap();
    let start = core.now_ms();
    let look = |core: &mut Core, after_ms: i64| {
        core.clock = Arc::new(FixedClock(start + after_ms));
        crate::moves::advance(core).unwrap();
        core.move_progress().give_back.attempts()
    };
    // The waits between attempts are 500 ms, 1 s and 2 s.
    for (after_ms, attempts) in [(0, 1), (1, 1), (499, 1), (500, 2), (1_499, 2), (1_500, 3)] {
        assert_eq!(look(&mut core, after_ms), attempts, "after {after_ms} ms");
        assert_eq!(said(&core), (MoveState::Committing, None));
    }
    store.refuse_move_writes(false).unwrap();
    assert_eq!(look(&mut core, 3_499), 3, "the wait has not ended");
    assert_eq!(look(&mut core, 3_500), 0);
    assert_eq!(said(&core), prepared_again());
    crate::test_paths::remove_after(core, directory);
}

#[test]
fn a_commit_whose_receipt_is_not_written_is_repeated_as_the_row_says() {
    let (mut core, directory, _) = moving(MoveState::Prepared);
    // The read's result waits for a tick, so the read stays under way.
    core.background = Background::default();
    let (connection, _receiver) = handshaken_connection(&mut core);
    let store = DatabaseProbe::open(&directory).unwrap();
    store.refuse_client_receipts(true).unwrap();
    assert!(commit_of(&mut core, &connection).is_err());
    assert!(core.background.is_active(&commit_key(MOVE)));
    store.refuse_client_receipts(false).unwrap();
    let repeated = commit_of(&mut core, &connection).unwrap();
    assert_eq!(repeated["state"], "committing");
    assert_eq!(said(&core), (MoveState::Committing, None));
    crate::test_paths::remove_after(core, directory);
}

#[test]
fn a_row_whose_read_runs_is_left_as_it_is() {
    let (mut core, directory, _) = moving(MoveState::Committing);
    core.background.busy(&commit_key(MOVE));
    let (connection, _receiver) = handshaken_connection(&mut core);
    let refused = cancel_of(&mut core, &connection).unwrap_err();
    assert!(matches!(refused, errors::Error::PaneBusy(_)), "{refused:?}");
    crate::moves::advance(&mut core).unwrap();
    assert_eq!(said(&core), (MoveState::Committing, None));
    assert_eq!(status_of(&mut core, &connection)["state"], "committing");
    crate::test_paths::remove_after(core, directory);
}

#[test]
fn a_commit_missing_what_its_read_needs_leaves_the_row_prepared() {
    for missing in ["branch", "head"] {
        let (mut core, directory, mut row) = moving(MoveState::Prepared);
        match missing {
            "branch" => row.branch = None,
            _ => row.head = None,
        }
        write(&mut core, &row);
        let (connection, _receiver) = handshaken_connection(&mut core);
        assert!(commit_of(&mut core, &connection).is_err(), "no {missing}");
        assert_eq!(said(&core), (MoveState::Prepared, None), "no {missing}");
        // Nothing was remembered: the same request is judged again.
        assert!(commit_of(&mut core, &connection).is_err(), "no {missing}");
        let cancelled = cancel_of(&mut core, &connection).unwrap();
        assert_eq!(cancelled["state"], "released", "no {missing}");
        crate::test_paths::remove_after(core, directory);
    }
}

#[test]
fn a_commit_whose_read_the_pool_would_skip_is_refused_and_the_row_stays_prepared() {
    let (mut core, directory, _) = moving(MoveState::Prepared);
    // A key that does not accept is one the pool starts nothing for, and says so to nobody.
    core.background.busy(&commit_key(MOVE));
    let (connection, _receiver) = handshaken_connection(&mut core);
    let refused = commit_of(&mut core, &connection).unwrap_err();
    assert!(matches!(refused, errors::Error::PaneBusy(_)), "{refused:?}");
    assert_eq!(said(&core), (MoveState::Prepared, None));
    crate::test_paths::remove_after(core, directory);
}

#[test]
fn a_committed_moves_artifacts_are_swept_on_restart_while_prepared_stays() {
    let (mut core, directory, committed) = moving(MoveState::Committed);
    let prepared = MoveRow {
        move_id: "move-prepared".into(),
        state: MoveState::Prepared,
        ..committed
    };
    super::super::stage::save_engine_row(&mut core, &prepared, json!({}), Vec::new()).unwrap();
    let committed_dir = artifacts::ensure_directory(&directory, MOVE).unwrap();
    let prepared_dir = artifacts::ensure_directory(&directory, "move-prepared").unwrap();
    std::fs::write(committed_dir.join(artifacts::TRANSCRIPT_FILE), b"{}").unwrap();
    std::fs::write(prepared_dir.join(artifacts::TRANSCRIPT_FILE), b"{}").unwrap();
    std::thread::sleep(std::time::Duration::from_millis(20));

    drop(core);
    let mut core = Core::open(&directory).unwrap();
    super::super::wait_for_moves(&mut core);

    assert!(!committed_dir.exists(), "committed artifacts stayed");
    assert!(prepared_dir.exists(), "prepared artifacts were swept");
    crate::test_paths::remove_after(core, directory);
}
