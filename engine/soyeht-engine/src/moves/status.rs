//! What the engine says of its moves: `move.status`, the `moves` section of the snapshot, the
//! `move.updated` event and the `move.progress` report (contract 26, sections 8.2 and 9.3).

use super::commit;
use crate::{
    core::Core,
    dispatch::Outcome,
    errors::{self, Result},
    model,
};
use serde_json::Value;
use soyeht_protocol::{
    MoveContinuation, MoveInfo, MovePhase, MoveProgressEvent, MoveSide, MoveState,
    MoveStatusParams, MoveStatusResult, MoveUpdatedDraft, MoveWarning, PaneMove, event,
};
use soyeht_store::moves::{self, MoveRow};

/// The part of a pane's state a move holds: what a client reads in `Pane.move`.
pub(super) fn pane_move(row: &MoveRow) -> PaneMove {
    PaneMove {
        move_id: row.move_id.clone(),
        state: row.state.clone(),
        peer: row.peer.clone(),
        at: row.committed_unix.and_then(rfc3339),
        warnings: None,
    }
}

/// A time of a row, as the events say it.
pub(super) fn rfc3339(unix: i64) -> Option<String> {
    chrono::DateTime::from_timestamp(unix, 0)
        .map(|time| time.to_rfc3339_opts(chrono::SecondsFormat::Secs, true))
}

/// The `move.updated` event of the move as its row says it now. The manifest travels once, with
/// `prepared`.
pub(super) fn updated(row: &MoveRow, with_manifest: bool) -> Result<(String, Value)> {
    updated_with(row, with_manifest, None)
}

/// The change that saves `row` with its `event`, as one commit with the pane's.
pub(super) fn row_changes(row: &MoveRow, event: (String, Value)) -> crate::agents::Changes {
    crate::agents::Changes {
        moves: Some(row.clone()),
        events: vec![event],
        ..crate::agents::Changes::default()
    }
}

/// [`updated`] with the warnings the arrival ends with.
pub(super) fn updated_with(
    row: &MoveRow,
    with_manifest: bool,
    warnings: Option<Vec<MoveWarning>>,
) -> Result<(String, Value)> {
    let MoveInfo {
        move_id,
        side,
        state,
        pane_id,
        workspace_id,
        peer,
        reason,
        commit_seq,
        branch,
        continuation,
        ..
    } = info(row, false);
    model::pending(&MoveUpdatedDraft {
        move_id,
        side,
        state,
        pane_id,
        workspace_id,
        peer,
        reason,
        manifest: row.manifest.clone().filter(|_| with_manifest),
        warnings,
        continuation,
        commit_seq,
        branch,
    })
}

/// The move as `move.status` and the snapshot list it. `status` adds the manifest of an open
/// move, which a carrier that missed `move.updated` needs to finish its copy.
fn info(row: &MoveRow, with_manifest: bool) -> MoveInfo {
    MoveInfo {
        move_id: row.move_id.clone(),
        side: row.side.clone(),
        state: row.state.clone(),
        pane_id: row.pane_id.clone(),
        workspace_id: row.workspace_id.clone(),
        peer: Some(row.peer.clone()),
        reason: row.reason.clone(),
        commit_seq: row.commit_seq.map(|seq| seq.to_string()),
        branch: row.branch.clone(),
        // The session continues with the harness's own memory when the source sent its files
        // and the target placed them: the move has no reason for the package (section 6.2).
        continuation: (row.side == MoveSide::Target && row.state == MoveState::Started).then(
            || {
                let carried = row.manifest.as_ref().is_some_and(|manifest| {
                    manifest
                        .artifacts
                        .iter()
                        .any(|artifact| artifact.kind == soyeht_protocol::MoveArtifactKind::Native)
                });
                if carried && row.reason.is_none() {
                    MoveContinuation::Native
                } else {
                    MoveContinuation::Package
                }
            },
        ),
        manifest: row
            .manifest
            .clone()
            .filter(|_| with_manifest && !row.is_final()),
    }
}

/// `move.status`: the move named, whatever state it is in, or every move that is not final.
pub(super) fn status(core: &mut Core, params: &Value) -> Result<Outcome> {
    let request: MoveStatusParams = model::typed_params(params)?;
    give_back_unread(core);
    let rows = match request.move_id {
        Some(id) => vec![
            moves::get(&core.store, &id)
                .map_err(errors::storage)?
                .ok_or_else(|| errors::not_found("Move not found"))?,
        ],
        None => moves::open(&core.store).map_err(errors::storage)?,
    };
    let answer = MoveStatusResult {
        moves: rows.iter().map(|row| info(row, true)).collect(),
    };
    Ok(Outcome::Reply(model::to_value(&answer)?))
}

/// The `moves` section of the snapshot: the moves that are not final, so a client that connects
/// after a crash finds them.
pub(crate) fn snapshot(core: &mut Core) -> Result<Value> {
    give_back_unread(core);
    let rows = moves::open(&core.store).map_err(errors::storage)?;
    let items: Vec<MoveInfo> = rows.iter().map(|row| info(row, false)).collect();
    model::to_value(&items)
}

/// Gives back the commits no read is under way for before a client reads them. A store that does
/// not take the write leaves the read as it was, and the next look tries again.
fn give_back_unread(core: &mut Core) {
    errors::log_if_failed("engine.move_commit_write_failed", commit::settle_all(core));
}

/// Tells the clients how far a phase of the move has come, at most once in
/// `x-clientPolicy.move.progressMs` unless `force` says this is the end of the phase.
pub(super) fn progress(
    core: &mut Core,
    move_id: &str,
    phase: MovePhase,
    done: u32,
    total: u32,
    force: bool,
) {
    let now = core.now_ms();
    if !force && !core.move_progress().due(move_id, now) {
        return;
    }
    let report = MoveProgressEvent {
        move_id: move_id.to_owned(),
        phase,
        done,
        total,
    };
    let sent = model::to_value(&report)
        .and_then(|params| core.transient_event(event::MOVE_PROGRESS, params));
    errors::log_if_failed("engine.move_progress_failed", sent);
}

/// Forgets when the move last reported, once it is over.
pub(super) fn forget(core: &mut Core, move_id: &str) {
    core.move_progress().forget(move_id);
}
