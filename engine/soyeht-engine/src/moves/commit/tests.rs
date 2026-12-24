//! The source rows of a commit that no read is under way for, set up in the store as a result the
//! engine could not apply leaves them, and the commits whose read cannot start.

use super::*;
use crate::test_panes::{core_with_agent, handshaken_connection};
use soyeht_protocol::MovePeer;

const MOVE: &str = "move";

/// A core with a move of its agent pane in `state`, holding what a packing leaves on the row.
fn moving(state: MoveState) -> (Core, PathBuf, MoveRow) {
    let (mut core, directory) = core_with_agent(&[]);
    let row = MoveRow {
        move_id: MOVE.into(),
        side: MoveSide::Source,
        state,
        pane_id: Some("agent".into()),
        workspace_id: Some("workspace".into()),
        peer: MovePeer {
            engine_id: "other".into(),
            name: "Studio".into(),
        },
        reason: None,
        branch: Some("main".into()),
        repository: None,
        worktree: None,
        head: Some("0".repeat(40)),
        manifest: None,
        commit_seq: None,
        committed_unix: None,
        created_unix: 0,
        updated_unix: 0,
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

#[test]
fn a_row_with_no_read_is_prepared_again_by_the_status_read_and_can_be_cancelled() {
    let (mut core, directory, _) = moving(MoveState::Committing);
    let (connection, _receiver) = handshaken_connection(&mut core);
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
fn the_tick_and_the_snapshot_give_a_row_with_no_read_back() {
    for by_tick in [true, false] {
        let (mut core, directory, _) = moving(MoveState::Committing);
        if by_tick {
            crate::moves::advance(&mut core).unwrap();
        } else {
            let listed = crate::moves::snapshot(&mut core).unwrap();
            assert_eq!(listed[0]["state"], "prepared", "{listed}");
        }
        assert_eq!(said(&core), prepared_again(), "by the tick: {by_tick}");
        crate::test_paths::remove_after(core, directory);
    }
}

#[test]
fn a_row_whose_read_runs_is_left_as_it_is() {
    let (mut core, directory, _) = moving(MoveState::Committing);
    core.background.busy(&commit_key(MOVE));
    let (connection, _receiver) = handshaken_connection(&mut core);
    crate::moves::advance(&mut core).unwrap();
    assert_eq!(status_of(&mut core, &connection)["state"], "committing");
    let refused = cancel_of(&mut core, &connection).unwrap_err();
    assert!(matches!(refused, errors::Error::PaneBusy(_)), "{refused:?}");
    assert_eq!(said(&core), (MoveState::Committing, None));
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
