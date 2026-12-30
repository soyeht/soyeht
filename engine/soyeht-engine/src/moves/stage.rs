//! The target's staging: the parts of a move that have arrived, and the end of a move that never
//! goes on (contract 26, sections 8.2 and 9.2).
//!
//! A part is a file `<kind>.<index>.part` in the move's folder, written whole or not at all, so a
//! part that is there is a part that arrived. Everything that reads or writes the folder is a
//! plain function over a path: the requests run it off the Core lock.

use super::{artifacts, manifest as limits_of, status};
use crate::{
    core::Core,
    errors::{self, Result},
    model,
};
use sha2::{Digest, Sha256};
use soyeht_platform::fs::{WriteMode, write_atomic};
use soyeht_protocol::{
    MoveArtifact, MoveArtifactKind, MoveManifest, MoveMissing, MoveSide, MoveState, limits,
};
use soyeht_store::moves::{self, MoveRow};
use std::{
    fs::{self, File},
    io::Read as _,
    path::{Path, PathBuf},
};

/// What the folder holds of a manifest.
pub(super) struct Held {
    /// How many parts are there, of every artifact.
    pub(super) count: u32,
    pub(super) missing: Vec<MoveMissing>,
}

pub(super) fn part_path(folder: &Path, kind: &MoveArtifactKind, index: u32) -> PathBuf {
    folder.join(format!("{}.{index}.part", errors::wire_name(kind)))
}

fn is_there(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|found| found.is_file())
}

/// The parts the folder holds and the ones it lacks, artifact by artifact.
pub(super) fn held(folder: &Path, manifest: &MoveManifest) -> Held {
    let mut count = 0;
    let mut missing = Vec::new();
    for artifact in &manifest.artifacts {
        let lacking: Vec<u32> = (0..artifact.parts)
            .filter(|index| {
                let there = is_there(&part_path(folder, &artifact.kind, *index));
                count += u32::from(there);
                !there
            })
            .collect();
        if !lacking.is_empty() {
            missing.push(MoveMissing {
                artifact: artifact.kind.clone(),
                indexes: lacking,
            });
        }
    }
    Held { count, missing }
}

/// Keeps part `index` of `kind`, whole or not at all.
pub(super) fn store_part(
    data: &Path,
    move_id: &str,
    kind: &MoveArtifactKind,
    index: u32,
    bytes: &[u8],
) -> Result<PathBuf> {
    let folder = artifacts::ensure_directory(data, move_id)?;
    write_atomic(
        &part_path(&folder, kind, index),
        bytes,
        WriteMode::OwnerOnly,
    )
    .map_err(errors::io)?;
    Ok(folder)
}

/// The bytes of an artifact whose parts are all there, in order. The manifest has bounded the
/// artifact by its kind's limit, so it fits in memory.
pub(super) fn read_whole(folder: &Path, artifact: &MoveArtifact) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    for index in 0..artifact.parts {
        File::open(part_path(folder, &artifact.kind, index))
            .and_then(|mut part| part.read_to_end(&mut bytes))
            .map_err(errors::io)?;
    }
    Ok(bytes)
}

/// The hash of an artifact whose parts are all there, read part by part.
fn whole_hash(folder: &Path, artifact: &MoveArtifact) -> Result<String> {
    let mut whole = Sha256::new();
    let mut buffer = vec![0u8; limits::MOVE_PART_BYTES];
    for index in 0..artifact.parts {
        let mut file = File::open(part_path(folder, &artifact.kind, index)).map_err(errors::io)?;
        loop {
            let read = file.read(&mut buffer).map_err(errors::io)?;
            if read == 0 {
                break;
            }
            whole.update(&buffer[..read]);
        }
    }
    Ok(format!("{:x}", whole.finalize()))
}

/// Reads an artifact that has every part against the hash the manifest gave it as a whole. One
/// that does not match is dropped, every part of it, so the carrier is told to send it again
/// (contract 26, section 8.3). Returns whether the artifact was dropped.
pub(super) fn verify_whole(folder: &Path, artifact: &MoveArtifact) -> Result<bool> {
    let complete =
        (0..artifact.parts).all(|index| is_there(&part_path(folder, &artifact.kind, index)));
    if !complete || whole_hash(folder, artifact)? == artifact.sha256 {
        return Ok(false);
    }
    for index in 0..artifact.parts {
        match fs::remove_file(part_path(folder, &artifact.kind, index)) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(errors::io(error)),
        }
    }
    Ok(true)
}

/// The size part `index` of `artifact` must have, which the manifest fixes.
pub(super) fn expected_size(artifact: &MoveArtifact, index: u32) -> Result<u64> {
    Ok(limits_of::part_size(limits_of::bytes_of(artifact)?, index))
}

/// Marks a receiving move as `received` once nothing is lacking, with the event clients read.
pub(super) fn mark_received(
    row: &mut MoveRow,
    missing: &[MoveMissing],
) -> Result<Vec<(String, serde_json::Value)>> {
    if missing.is_empty() && row.state == MoveState::Receiving {
        row.state = MoveState::Received;
        Ok(vec![status::updated(row, false)?])
    } else {
        Ok(Vec::new())
    }
}

/// Saves the row and the answer as one commit under the request's key, and tells the clients.
pub(super) fn save_row(
    core: &mut Core,
    user: (&str, &str, &serde_json::Value),
    row: &MoveRow,
    result: serde_json::Value,
    events: Vec<(String, serde_json::Value)>,
) -> Result<serde_json::Value> {
    let (connection, method, params) = user;
    let saved = row.clone();
    let mutation = core.mutate(connection, method, params, move |tx| {
        moves::save(tx, &saved)?;
        Ok((result, events))
    })?;
    Ok(mutation.result)
}

/// What a step of a target's move finds when a request for it comes.
pub(super) enum Opened {
    /// The same request was answered before: the answer it got.
    Repeated(serde_json::Value),
    /// The row of the move this engine holds as the target.
    Row(Box<MoveRow>),
}

/// Opens a request that mutates a target's move: the answer of a repeated request, else the row,
/// or `not_found`.
pub(super) fn open_target(
    core: &mut Core,
    connection: &str,
    method: &str,
    params: &serde_json::Value,
    move_id: &str,
) -> Result<Opened> {
    if let Some(result) = core.repeated_mutation(connection, method, params)? {
        return Ok(Opened::Repeated(result));
    }
    moves::get(&core.store, move_id)
        .map_err(errors::storage)?
        .filter(|row| row.side == MoveSide::Target)
        .map(|row| Opened::Row(Box::new(row)))
        .ok_or_else(|| errors::not_found("Move not found"))
}

/// Saves a row alone (a pane that is gone keeps only the row, and the engine's own changes have no
/// pane to carry), with the `result` of the request that asked for it, and tells the clients.
pub(super) fn save_engine_row(
    core: &mut Core,
    row: &MoveRow,
    result: serde_json::Value,
    events: Vec<(String, serde_json::Value)>,
) -> Result<()> {
    let saved = row.clone();
    let mutation = crate::ports::StorePort::mutate(
        &mut core.store,
        "engine-move",
        &uuid::Uuid::new_v4().to_string(),
        "transition",
        move |tx| {
            moves::save(tx, &saved)?;
            Ok((result, events))
        },
    )
    .map_err(errors::storage)?;
    core.publish(&mutation.events)
}

/// Ends a target's move: `cancelled` with `reason`, its staging taken away, and the pane and the
/// worktree an arrival made removed (a worktree with changes is kept and said so).
pub(super) fn cancel_row(
    core: &mut Core,
    mut row: MoveRow,
    reason: &str,
    user: Option<(&str, &str, &serde_json::Value)>,
) -> Result<serde_json::Value> {
    let worktree = super::clean::of(&row);
    let arrival = row.pane_id.clone().filter(|pane| {
        core.panes
            .get(pane)
            .is_some_and(|running| !running.stored.closed)
    });
    row.state = MoveState::Cancelled;
    row.reason = Some(reason.to_owned());
    row.updated_unix = core.now_unix();
    let result = model::to_value(&soyeht_protocol::MoveStateResult {
        state: MoveState::Cancelled,
    })?;
    match arrival {
        Some(pane) => {
            let event = status::updated(&row, false)?;
            super::arrival::close(core, &pane, &row, event, user, result.clone())?;
        }
        None => super::prepare::write(core, &row, false, user, result.clone())?,
    }
    status::forget(core, &row.move_id);
    super::commit::clean(core, &row.move_id, "cancelled")?;
    if let Some(worktree) = worktree {
        super::clean::after_cancel(core, &row, worktree)?;
    }
    super::clone::after_cancel(core, &row)?;
    Ok(result)
}

/// `move.cancel` on a target: any move that has not started ends `cancelled`, and one that has
/// started or was cancelled already answers what it is, so a carrier that lost the answer asks
/// again and learns it (contract 26, section 8.3).
pub(super) fn cancel(
    core: &mut Core,
    connection: &str,
    params: &serde_json::Value,
    row: MoveRow,
) -> Result<serde_json::Value> {
    match row.state {
        MoveState::Receiving | MoveState::Received | MoveState::Arrived => cancel_row(
            core,
            row,
            "cancelled",
            Some((connection, soyeht_protocol::method::MOVE_CANCEL, params)),
        ),
        MoveState::Started | MoveState::Cancelled => {
            model::to_value(&soyeht_protocol::MoveStateResult { state: row.state })
        }
        _ => Err(errors::pane_busy("The move is working")),
    }
}

/// How often `advance` looks for a move that has waited too long, in seconds: a quarter of the
/// shortest wait, within a second and a minute.
fn scan_every(core: &Core) -> i64 {
    let shortest = core.hooks.move_idle_sec().min(core.hooks.move_stage_sec());
    (shortest / 4).clamp(1, 60) as i64
}

/// Cancels the moves nobody carries on: a `receiving` or `received` one with no request for
/// `moveIdleHours`, an `arrived` one nobody started in `moveStageDays` (contract 26, section
/// 8.2). The reason is `expired`.
pub(super) fn expire(core: &mut Core) -> Result<()> {
    let now_ms = core.now_ms();
    let every = scan_every(core);
    if !core.move_progress().expiry_due(now_ms, every) {
        return Ok(());
    }
    let (idle, stage) = (core.hooks.move_idle_sec(), core.hooks.move_stage_sec());
    let now = core.now_unix();
    for row in moves::open(&core.store).map_err(errors::storage)? {
        let wait = match (&row.side, &row.state) {
            (MoveSide::Target, MoveState::Receiving | MoveState::Received) => idle,
            (MoveSide::Target, MoveState::Arrived) => stage,
            _ => continue,
        };
        if now.saturating_sub(row.updated_unix) >= i64::try_from(wait).unwrap_or(i64::MAX) {
            // One move that cannot end must not keep the others from ending.
            if let Err(error) = cancel_row(core, row, "expired", None) {
                soyeht_platform::log::failure("engine.move_expire_failed", &error);
            }
        }
    }
    Ok(())
}
