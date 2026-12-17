//! `move.start`: the target starts the agent of an arrival, after the source committed (contract
//! 26, sections 6.1, 6.4 and 8.1).
//!
//! The engine of the target does not know the source, so it cannot check the order: the carrier
//! is bound by it, and the `commitSeq` it brings is kept in the row. A start without one is
//! refused. The conversation continues from the package (contract 26, section 6.1): no harness
//! declares how its own session files are placed yet, so a native artifact, if one comes, is
//! never placed and the result says so.

use super::{refused_by_target, stage, status, target};
use crate::{
    agents::{Changes, handover},
    core::Core,
    dispatch::Outcome,
    errors::{self, Result},
    model,
};
use serde_json::Value;
use soyeht_protocol::{
    MoveArtifactKind, MoveSide, MoveStartParams, MoveState, MoveStateResult, PaneState, method,
};
use soyeht_store::moves;

/// Why the move continued from the package when its source sent the session's own files.
const NATIVE_UNSUPPORTED: &str = "native_unsupported";

/// `move.start`.
pub(super) fn start(core: &mut Core, connection: &str, params: &Value) -> Result<Outcome> {
    let request: MoveStartParams = model::typed_params(params)?;
    if let Some(result) = core.repeated_mutation(connection, method::MOVE_START, params)? {
        return Ok(Outcome::Reply(result));
    }
    let mut row = moves::get(&core.store, &request.move_id)
        .map_err(errors::storage)?
        .filter(|row| row.side == MoveSide::Target)
        .ok_or_else(|| errors::not_found("Move not found"))?;
    match row.state {
        MoveState::Arrived => {}
        MoveState::Started => {
            return Ok(Outcome::Reply(model::to_value(&MoveStateResult {
                state: MoveState::Started,
            })?));
        }
        MoveState::Materializing | MoveState::Receiving | MoveState::Received => {
            return Err(errors::pane_busy("The arrival is not ready"));
        }
        _ => return Err(errors::not_found("Move not found")),
    }
    let seq = request
        .commit_seq
        .parse::<u64>()
        .ok()
        .filter(|seq| *seq > 0)
        .ok_or_else(|| errors::invalid("A start needs the commitSeq of the source"))?;
    let manifest = errors::required(row.manifest.clone(), "The move has no manifest")?;
    let pane = row
        .pane_id
        .clone()
        .filter(|pane| core.panes.get(pane).is_some_and(|open| !open.stored.closed));
    let Some(pane) = pane else {
        stage::cancel_row(core, row, "pane_closed", None)?;
        return Err(errors::not_found("The arrival was closed"));
    };
    if let Some(reason) = target::harness_refusal(core, &manifest.pane.harness) {
        return Err(refused_by_target(reason, "The harness cannot run here"));
    }
    let mut saved = core.pane(&pane)?.stored.clone();
    let mut state = core.agent_state(&pane)?;
    let branch = row
        .branch
        .clone()
        .unwrap_or_else(|| manifest.branch.clone());
    handover::queue_move_start(
        &core.store,
        &saved,
        &mut state,
        (&row.peer.name, &branch),
        request.r#continue,
        &core.timestamp(),
    )?;
    row.state = MoveState::Started;
    row.commit_seq = Some(seq);
    row.reason = manifest
        .artifacts
        .iter()
        .any(|artifact| artifact.kind == MoveArtifactKind::Native)
        .then(|| NATIVE_UNSUPPORTED.to_owned());
    row.updated_unix = core.now_unix();
    // The pane is an ordinary one from here: a restart starts it as it starts any other.
    saved.pane.r#move = None;
    saved.pane.state = PaneState::Starting;
    saved.pane.phrase = "Starting agent".into();
    let result = model::to_value(&MoveStateResult {
        state: MoveState::Starting,
    })?;
    let changes = Changes {
        moves: Some(row.clone()),
        events: vec![status::updated(&row, false)?],
        ..Changes::default()
    };
    core.commit_agent(
        saved,
        state,
        changes,
        Some((connection, method::MOVE_START, params)),
        result.clone(),
    )?;
    status::forget(core, &row.move_id);
    super::commit::clean(core, &row.move_id, "started")?;
    core.spawn_then_reply(&pane, result)
}
