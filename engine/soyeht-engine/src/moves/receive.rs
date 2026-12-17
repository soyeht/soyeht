//! `move.receive`: the target accepts the manifest of a move and starts to hold its parts
//! (contract 26, sections 7.1, 8.2 and 9.2).
//!
//! The manifest is checked as what a stranger wrote (`manifest`), the workspace the person chose
//! is read for its repository, trust and room, and the move is bound to its manifest: the same
//! manifest again answers what the target holds, another one is `idempotency_conflict`. The
//! repository is read off the Core lock.

use super::{
    manifest, refused_by_target, stage, status,
    target::{self, Candidate},
};
use crate::{
    core::Core,
    dispatch::Outcome,
    errors::{self, Result},
    model,
    offload::Offload,
    project_trust,
};
use serde_json::Value;
use soyeht_protocol::{
    MoveManifest, MoveMissing, MovePeer, MoveReceiveParams, MoveReceiveResult, MoveRefusal,
    MoveSide, MoveState, limits, method,
};
use soyeht_store::moves::{self, MoveRow};
use soyeht_vcs::carry::is_move_id;
use std::{path::Path, time::Duration};

/// Reading the workspace's repository and the room of the disk.
const DEADLINE: Duration = Duration::from_secs(30);

pub(super) fn receive(core: &mut Core, connection: &str, params: &Value) -> Result<Outcome> {
    let request: MoveReceiveParams = model::typed_params(params)?;
    if let Some(result) = core.repeated_mutation(connection, method::MOVE_RECEIVE, params)? {
        return Ok(Outcome::Reply(result));
    }
    if !is_move_id(&request.move_id) {
        return Err(errors::invalid("A move id holds letters, digits, - and _"));
    }
    if let Some(held) = moves::get(&core.store, &request.move_id).map_err(errors::storage)? {
        return again(core, connection, params, &request, held);
    }
    manifest::check(&request.manifest, &request.move_id)?;
    if target::active(core)? >= limits::MOVE_ACTIVE {
        return Err(refused_by_target(
            MoveRefusal::TooManyMoves,
            "Too many moves are open",
        ));
    }
    let workspace = model::workspace(&core.store, &request.workspace_id)?;
    if let Some(reason) = target::harness_refusal(core, &request.manifest.pane.harness) {
        return Err(refused_by_target(reason, "The harness cannot run here"));
    }
    let candidate = Candidate {
        trust: project_trust::project_trust(&core.store, &workspace.path)?,
        workspace_id: workspace.workspace_id,
        name: workspace.name,
        path: workspace.path,
    };
    let data = core.directory.clone();
    let (connection, params) = (connection.to_owned(), params.clone());
    let probed = candidate.clone();
    Ok(Outcome::Offload(Offload::new(
        "Receiving the move timed out",
        DEADLINE,
        move || target::probe(std::slice::from_ref(&probed), &data),
        move |core, probe| {
            let probe = probe?;
            begin(core, &connection, &params, request, &candidate, &probe).map(Outcome::Reply)
        },
    )))
}

/// Under the lock again: the checks the read decides, then the row.
fn begin(
    core: &mut Core,
    connection: &str,
    params: &Value,
    request: MoveReceiveParams,
    candidate: &Candidate,
    probe: &target::Probe,
) -> Result<Value> {
    // Another request for the same move may have come in while the repository was being read.
    if let Some(held) = moves::get(&core.store, &request.move_id).map_err(errors::storage)? {
        return answer_again(core, connection, params, &request, held);
    }
    if target::active(core)? >= limits::MOVE_ACTIVE {
        return Err(refused_by_target(
            MoveRefusal::TooManyMoves,
            "Too many moves are open",
        ));
    }
    let same = request.confirm_same_repository.unwrap_or(false);
    target::receive_refusal(
        candidate,
        probe,
        (&request.manifest.repo_key, same),
        manifest::total_bytes(&request.manifest),
    )?;
    let now = core.now_unix();
    let row = MoveRow {
        move_id: request.move_id.clone(),
        side: MoveSide::Target,
        state: MoveState::Receiving,
        pane_id: None,
        workspace_id: Some(request.workspace_id.clone()),
        peer: MovePeer {
            engine_id: request.peer.engine_id.clone(),
            name: crate::text_reduction::name(&request.peer.name),
        },
        reason: None,
        stop_turn: false,
        branch: Some(request.manifest.branch.clone()),
        head: Some(request.manifest.head.clone()),
        manifest: Some(request.manifest.clone()),
        commit_seq: None,
        committed_unix: None,
        created_unix: now,
        updated_unix: now,
    };
    let result = model::to_value(&MoveReceiveResult {
        state: MoveState::Receiving,
        missing: every_part(&request.manifest),
    })?;
    let events = vec![status::updated(&row, false)?];
    stage::save_row(
        core,
        (connection, method::MOVE_RECEIVE, params),
        &row,
        result,
        events,
    )
}

/// Every part of every artifact: what a move that holds none lacks.
fn every_part(manifest: &MoveManifest) -> Vec<MoveMissing> {
    manifest
        .artifacts
        .iter()
        .map(|artifact| MoveMissing {
            artifact: artifact.kind.clone(),
            indexes: (0..artifact.parts).collect(),
        })
        .collect()
}

/// The move is held already: the same manifest asks what is lacking, another one conflicts.
fn again(
    core: &mut Core,
    connection: &str,
    params: &Value,
    request: &MoveReceiveParams,
    held: MoveRow,
) -> Result<Outcome> {
    if held.side != MoveSide::Target || held.manifest.as_ref() != Some(&request.manifest) {
        return Err(errors::idempotency_conflict(
            "The move id belongs to another move",
        ));
    }
    if !matches!(held.state, MoveState::Receiving | MoveState::Received) {
        let result = result_of(&held, Vec::new())?;
        return Ok(Outcome::Reply(result));
    }
    let folder = super::artifacts::directory(&core.directory, &request.move_id);
    let (connection, params, request) = (connection.to_owned(), params.clone(), request.clone());
    let manifest = request.manifest.clone();
    Ok(Outcome::Offload(Offload::new(
        "Reading the parts of the move timed out",
        DEADLINE,
        move || Ok(stage::held(Path::new(&folder), &manifest)),
        move |core, held_parts| {
            let held = moves::get(&core.store, &request.move_id)
                .map_err(errors::storage)?
                .ok_or_else(|| errors::not_found("Move not found"))?;
            answer_with(core, &connection, &params, held, held_parts?.missing).map(Outcome::Reply)
        },
    )))
}

/// The answer of a move held already, when it needs no read of the folder.
fn answer_again(
    core: &mut Core,
    connection: &str,
    params: &Value,
    request: &MoveReceiveParams,
    held: MoveRow,
) -> Result<Value> {
    if held.side != MoveSide::Target || held.manifest.as_ref() != Some(&request.manifest) {
        return Err(errors::idempotency_conflict(
            "The move id belongs to another move",
        ));
    }
    let missing = every_part(&request.manifest);
    answer_with(core, connection, params, held, missing)
}

fn result_of(held: &MoveRow, missing: Vec<MoveMissing>) -> Result<Value> {
    model::to_value(&MoveReceiveResult {
        state: held.state.clone(),
        missing,
    })
}

/// A request is a sign the carrier is alive: a move still being received starts its wait again.
fn answer_with(
    core: &mut Core,
    connection: &str,
    params: &Value,
    mut held: MoveRow,
    missing: Vec<MoveMissing>,
) -> Result<Value> {
    if !matches!(held.state, MoveState::Receiving | MoveState::Received) {
        return result_of(&held, Vec::new());
    }
    held.updated_unix = core.now_unix();
    let result = result_of(&held, missing)?;
    stage::save_row(
        core,
        (connection, method::MOVE_RECEIVE, params),
        &held,
        result,
        Vec::new(),
    )
}
