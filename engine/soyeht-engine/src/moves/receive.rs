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
use crate::{core::Core, dispatch::Outcome, offload::Offload};
use crate::{
    errors::{self, Result},
    model,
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
    // The project the session arrives in: one this machine has open, or one it clones.
    let candidate = match (&request.workspace_id, request.clone.unwrap_or(false)) {
        (Some(id), false) => Some(target::candidate_of(
            core,
            model::workspace(&core.store, id)?,
        )?),
        (None, true) => {
            let origin = &request.manifest.origin;
            if !super::clone::remote(origin, core.hooks.clone_local_origins()) {
                return Err(refused_by_target(
                    MoveRefusal::RepositoryNotFound,
                    "The project cannot be cloned here",
                ));
            }
            None
        }
        _ => {
            return Err(errors::invalid(
                "A move names the project it arrives in or asks to clone it, not both or neither",
            ));
        }
    };
    crate::keep_awake::note_work(core);
    let data = core.directory.clone();
    let (connection, params) = (connection.to_owned(), params.clone());
    let probed: Vec<_> = candidate.iter().cloned().collect();
    let harness = request.manifest.pane.harness.clone();
    Ok(Outcome::Offload(Offload::new(
        "Receiving the move timed out",
        DEADLINE,
        move || target::probe(&probed, &data, &harness, None),
        move |core, probe| {
            let probe = probe?;
            begin(
                core,
                &connection,
                &params,
                request,
                candidate.as_ref(),
                &probe,
            )
            .map(Outcome::Reply)
        },
    )))
}

/// Under the lock again: the checks the read decides, then the row.
fn begin(
    core: &mut Core,
    connection: &str,
    params: &Value,
    request: MoveReceiveParams,
    candidate: Option<&Candidate>,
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
    if let (_, Some(reason)) = target::harness_of(core, probe) {
        return Err(refused_by_target(reason, "The harness cannot run here"));
    }
    let same = request.confirm_same_repository.unwrap_or(false);
    // The room is also what the other open moves still need for their parts and their worktrees.
    let held: u64 = moves::open(&core.store)
        .map_err(errors::storage)?
        .iter()
        .filter(|row| row.side == MoveSide::Target)
        .filter_map(|row| row.manifest.as_ref())
        .map(manifest::total_bytes)
        .sum();
    let total = manifest::total_bytes(&request.manifest).saturating_add(held);
    match candidate {
        Some(candidate) => {
            target::receive_refusal(candidate, probe, (&request.manifest.repo_key, same), total)?;
        }
        None => target::clone_refusal(probe, total)?,
    }
    let now = core.now_unix();
    let row = MoveRow {
        move_id: request.move_id.clone(),
        side: MoveSide::Target,
        state: MoveState::Receiving,
        pane_id: None,
        workspace_id: request.workspace_id.clone(),
        peer: MovePeer {
            engine_id: request.peer.engine_id.clone(),
            name: crate::text_reduction::name(&request.peer.name),
        },
        reason: None,
        branch: Some(request.manifest.branch.clone()),
        repository: None,
        worktree: None,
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
    same_move(&held, request)?;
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
    same_move(&held, request)?;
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

/// The held row is the target side of the move the request describes, or the id belongs to another.
fn same_move(held: &MoveRow, request: &MoveReceiveParams) -> Result<()> {
    if held.side == MoveSide::Target && held.manifest.as_ref() == Some(&request.manifest) {
        return Ok(());
    }
    Err(errors::idempotency_conflict(
        "The move id belongs to another move",
    ))
}
