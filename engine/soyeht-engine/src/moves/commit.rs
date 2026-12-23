//! `move.commit`, `move.cancel` and the release that lifts the fence (contract 26, sections 5.1,
//! 8.2 and 8.3).
//!
//! The commit reads the folder again, off the Core lock, and is the source's point of no return:
//! the pane becomes the record and `commitSeq` is written in the same commit. A cancel of a
//! source that has committed is judged here, by this engine's own clock.

use super::{artifacts, check, prepare, refused, rules, status};
use crate::agents::state::Phase;
use crate::errors::{self, Result};
use crate::{core::Core, dispatch::Outcome, model};
use serde_json::{Value, json};
use soyeht_protocol::{
    MoveCancelParams, MoveCommitParams, MoveRefusal, MoveSide, MoveState, MoveStateResult, method,
};
use soyeht_store::moves::{self, MoveRow};
use soyeht_vcs::carry::Capture;
use std::path::PathBuf;

fn commit_key(move_id: &str) -> String {
    format!("move-commit:{move_id}")
}

fn state_reply(state: MoveState) -> Result<Outcome> {
    Ok(Outcome::Reply(model::to_value(&MoveStateResult { state })?))
}

fn held(core: &Core, move_id: &str) -> Result<MoveRow> {
    moves::get(&core.store, move_id)
        .map_err(errors::storage)?
        .filter(|row| row.side == MoveSide::Source)
        .ok_or_else(|| errors::not_found("Move not found"))
}

/// `move.commit`: answers `committing` at once and reads the folder again off the lock.
pub(super) fn commit(core: &mut Core, connection: &str, params: &Value) -> Result<Outcome> {
    let request: MoveCommitParams = model::typed_params(params)?;
    if let Some(result) = core.repeated_mutation(connection, method::MOVE_COMMIT, params)? {
        return Ok(Outcome::Reply(result));
    }
    let mut row = held(core, &request.move_id)?;
    match row.state {
        MoveState::Prepared => {}
        // A second commit waits for the one that is reading, and one after it is the same answer.
        MoveState::Committing | MoveState::Committed => return state_reply(row.state),
        MoveState::Preparing => {
            return Err(errors::pane_busy("The move is still being prepared"));
        }
        _ => return Err(errors::not_found("Move not found")),
    }
    row.state = MoveState::Committing;
    row.updated_unix = core.now_unix();
    let result = model::to_value(&MoveStateResult {
        state: MoveState::Committing,
    })?;
    prepare::write(
        core,
        &row,
        false,
        Some((connection, method::MOVE_COMMIT, params)),
        result.clone(),
    )?;
    start_read(core, &row)?;
    Ok(Outcome::Reply(result))
}

/// Reads the folder again off the lock and compares it with what the packing captured. The delay
/// a test asks for (`Hooks::move_commit_delay`) is served here, off the lock.
fn start_read(core: &mut Core, row: &MoveRow) -> Result<()> {
    let pane = errors::required(row.pane_id.clone(), "The move has no pane")?;
    let folder = PathBuf::from(&core.pane(&pane)?.stored.pane.cwd);
    let id = row.move_id.clone();
    let branch = errors::required(row.branch.clone(), "The move has no branch")?;
    let head = errors::required(row.head.clone(), "The move has no head")?;
    let delay = core.hooks.move_commit_delay();
    core.spawn_background(
        commit_key(&id),
        move || {
            std::thread::sleep(delay);
            let capture =
                Capture::restore(&folder, &id, &branch, &head, &rules()).map_err(check::failure)?;
            capture.confirm(&folder, &rules()).map_err(check::failure)
        },
        {
            let id = row.move_id.clone();
            move |core, unchanged: Result<bool>| finish_read(core, &id, unchanged)
        },
    )
}

/// Applies the second read under the lock: `committed` when the folder is what was captured,
/// `prepared` again with `changed_since_prepare` when it is not.
fn finish_read(core: &mut Core, move_id: &str, unchanged: Result<bool>) -> Result<()> {
    let mut row = held(core, move_id)?;
    if row.state != MoveState::Committing {
        return Ok(());
    }
    row.updated_unix = core.now_unix();
    match unchanged {
        Ok(true) => match moves::next_commit_seq(&core.store) {
            Ok(seq) => {
                row.state = MoveState::Committed;
                row.reason = None;
                row.commit_seq = Some(seq);
                row.committed_unix = Some(core.now_unix());
            }
            Err(error) => {
                soyeht_platform::log::failure(
                    "engine.move_commit_seq_failed",
                    &errors::storage(error),
                );
                row.state = MoveState::Prepared;
                row.reason = Some("commit_failed".into());
            }
        },
        Ok(false) => {
            row.state = MoveState::Prepared;
            row.reason = Some(errors::wire_name(&MoveRefusal::ChangedSincePrepare));
        }
        Err(error) => {
            // The read itself failed (git is gone, a timeout): nothing was decided, so the move
            // is as prepared as it was and the carrier may ask again.
            soyeht_platform::log::failure("engine.move_commit_failed", &error);
            row.state = MoveState::Prepared;
            row.reason = Some("commit_failed".into());
        }
    }
    let committed = row.state == MoveState::Committed;
    if let Err(error) = prepare::write(core, &row, false, None, json!({})) {
        // The row must not stay `committing` until a restart: say `prepared` again, and the
        // carrier asks again.
        soyeht_platform::log::failure("engine.move_commit_write_failed", &error);
        row.state = MoveState::Prepared;
        row.reason = Some("commit_failed".into());
        row.commit_seq = None;
        row.committed_unix = None;
        return prepare::write(core, &row, false, None, json!({}));
    }
    // The target has read what it needed before the commit: the parts are no longer served.
    if committed {
        clean(core, move_id, "committed")?;
    }
    Ok(())
}

/// A commit that was reading the folder when the engine stopped asks for nothing now: the carrier
/// is told it is `prepared` again and asks again.
pub(super) fn reconcile(core: &mut Core) -> Result<()> {
    let open = moves::open(&core.store).map_err(errors::storage)?;
    let held = open.iter().map(|row| row.move_id.clone()).collect();
    let data = core.directory.clone();
    let before = std::time::SystemTime::now();
    core.spawn_background(
        "move-sweep".to_owned(),
        move || {
            artifacts::sweep(&data, &held, before);
            Ok(())
        },
        |_, done: Result<()>| done,
    )?;
    for mut row in open {
        if row.side == MoveSide::Source && row.state == MoveState::Committing {
            row.state = MoveState::Prepared;
            row.updated_unix = core.now_unix();
            prepare::write(core, &row, false, None, json!({}))?;
        }
    }
    Ok(())
}

/// `move.cancel`: lifts the fence of a move that has not committed, and of a committed one only
/// when the target said it cancelled or the lease ran out and the person forces it.
pub(super) fn cancel(core: &mut Core, connection: &str, params: &Value) -> Result<Outcome> {
    let request: MoveCancelParams = model::typed_params(params)?;
    if let Some(result) = core.repeated_mutation(connection, method::MOVE_CANCEL, params)? {
        return Ok(Outcome::Reply(result));
    }
    let row = held(core, &request.move_id)?;
    let force = request.force.unwrap_or(false);
    let reason = match row.state {
        MoveState::Preparing | MoveState::Prepared if !force => "cancelled",
        MoveState::Committed if force => {
            let committed = row.committed_unix.unwrap_or(i64::MAX);
            if core.now_unix().saturating_sub(committed) < core.hooks.move_lease_sec() as i64 {
                return Err(refused(
                    MoveRefusal::LeaseRunning,
                    "The lease of the move has not ended",
                ));
            }
            "forced"
        }
        MoveState::Committed if request.target_cancelled == Some(true) => "cancelled",
        MoveState::Committed => {
            return Err(refused(
                MoveRefusal::AlreadyMoved,
                "The move committed: cancel it on the target first",
            ));
        }
        MoveState::Committing => {
            return Err(errors::pane_busy("The move is committing"));
        }
        MoveState::Released => return state_reply(MoveState::Released),
        _ if force => {
            return Err(errors::invalid(
                "Only a committed move can be released by force",
            ));
        }
        _ => return Err(errors::not_found("Move not found")),
    };
    let result = model::to_value(&MoveStateResult {
        state: MoveState::Released,
    })?;
    release(
        core,
        row,
        reason,
        Some((connection, method::MOVE_CANCEL, params)),
        result.clone(),
    )?;
    Ok(Outcome::Reply(result))
}

/// Ends the move for the source: the row is `released` with `reason`, the pane is free of it,
/// its artifacts are taken away off the lock, and the agent resumes as after a restart.
pub(super) fn release(
    core: &mut Core,
    mut row: MoveRow,
    reason: &str,
    user: Option<(&str, &str, &Value)>,
    result: Value,
) -> Result<()> {
    row.state = MoveState::Released;
    row.reason = Some(reason.to_owned());
    row.updated_unix = core.now_unix();
    prepare::write(core, &row, false, user, result)?;
    clean(core, &row.move_id, "released")?;
    status::forget(core, &row.move_id);
    // An agent the fence stopped comes back as after a restart. One whose turn was still ending
    // (the person cancelled during `stopTurn`) was never stopped and is left as it is.
    if let Some(pane) = row.pane_id.as_deref().filter(|pane| {
        core.panes
            .get(*pane)
            .is_some_and(|running| !running.stored.closed)
            && core
                .agents
                .get(pane)
                .is_some_and(|agent| agent.state.phase == Phase::Recovering)
    }) {
        let pane = pane.to_owned();
        let recovered = core.recover_missing_agent(&pane);
        core.spawn_begun(&pane, recovered);
    }
    Ok(())
}

/// Takes the artifacts of a move away, off the Core lock (a move holds up to `moveBytes`). `why`
/// keeps a second cleaning of the same move from being taken for the first.
pub(super) fn clean(core: &mut Core, move_id: &str, why: &str) -> Result<()> {
    let folder = artifacts::directory(&core.directory, move_id);
    core.spawn_background(
        format!("move-clean-{why}:{move_id}"),
        move || {
            artifacts::remove(&folder);
            Ok(())
        },
        |_, done: Result<()>| done,
    )
}
