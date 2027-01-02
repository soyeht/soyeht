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
    let row = target_row(&request, core.now_unix());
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
    let receiving = held.state == MoveState::Receiving;
    Ok(Outcome::Offload(Offload::new(
        "Reading the parts of the move timed out",
        DEADLINE,
        move || held_and_verified(Path::new(&folder), &manifest, receiving),
        move |core, held_parts| {
            let held = moves::get(&core.store, &request.move_id)
                .map_err(errors::storage)?
                .ok_or_else(|| errors::not_found("Move not found"))?;
            answer_with(core, &connection, &params, held, held_parts?.missing).map(Outcome::Reply)
        },
    )))
}

/// Reads what parts the folder holds, and when a receiving move lacks nothing, verifies every
/// whole artifact as the last part does (dropping any that do not match so they are resent).
fn held_and_verified(folder: &Path, manifest: &MoveManifest, verify: bool) -> Result<stage::Held> {
    let held = stage::held(folder, manifest);
    if !verify || !held.missing.is_empty() {
        return Ok(held);
    }
    let mut dropped = false;
    for artifact in &manifest.artifacts {
        dropped |= stage::verify_whole(folder, artifact)?;
    }
    Ok(if dropped {
        stage::held(folder, manifest)
    } else {
        held
    })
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
    // The last parts can have come while this looked at the disk, or before it did.
    let missing = if held.state == MoveState::Received {
        Vec::new()
    } else {
        missing
    };
    let events = stage::mark_received(&mut held, &missing)?;
    held.updated_unix = core.now_unix();
    let result = result_of(&held, missing)?;
    stage::save_row(
        core,
        (connection, method::MOVE_RECEIVE, params),
        &held,
        result,
        events,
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

/// The initial target row of a move: `branch` stays empty until `materialize` makes the move's own.
fn target_row(request: &MoveReceiveParams, now: i64) -> MoveRow {
    MoveRow {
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
        branch: None,
        repository: None,
        worktree: None,
        head: Some(request.manifest.head.clone()),
        manifest: Some(request.manifest.clone()),
        commit_seq: None,
        committed_unix: None,
        created_unix: now,
        updated_unix: now,
    }
}

/// The row of a move whose files are being prepared here, before anything is made.
#[cfg(test)]
pub(super) fn test_row(move_id: &str) -> MoveRow {
    MoveRow {
        move_id: move_id.into(),
        side: MoveSide::Target,
        state: MoveState::Materializing,
        pane_id: None,
        workspace_id: None,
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
    }
}

#[cfg(test)]
pub(super) fn test_manifest(move_id: &str) -> MoveManifest {
    let bytes = br#"{"version":1,"messages":[],"queue":[]}"#;
    let hash = crate::immutable_file::hex_digest(bytes);
    let empty = || soyeht_protocol::MoveFileList {
        names: Vec::new(),
        count: 0,
    };
    MoveManifest {
        move_id: move_id.into(),
        repo_key: "example.invalid/repo".into(),
        origin: "https://example.invalid/repo.git".into(),
        branch: "feature".into(),
        head: "0".repeat(40),
        subfolder: None,
        artifacts: vec![soyeht_protocol::MoveArtifact {
            kind: soyeht_protocol::MoveArtifactKind::Transcript,
            bytes: bytes.len().to_string(),
            sha256: hash.clone(),
            parts: 1,
            part_hashes: vec![hash],
        }],
        pane: soyeht_protocol::MovePaneSpec {
            name: "Agent".into(),
            harness: "harness".into(),
            model: None,
            effort: None,
            mode: None,
        },
        harness_version: None,
        harness_fingerprint: None,
        left_behind: soyeht_protocol::MoveLeftBehind {
            ignored: 0,
            large: empty(),
            secret: empty(),
        },
        source_name: "Studio".into(),
        at: "2026-01-01T00:00:00Z".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        offload::Background,
        test_panes::{core_with_agent, handshaken_connection},
    };
    use serde_json::json;
    use soyeht_protocol::MoveArtifactKind;

    const MOVE: &str = "move-one";
    const TRANSCRIPT: &[u8] = br#"{"version":1,"messages":[],"queue":[]}"#;

    fn manifest() -> MoveManifest {
        test_manifest(MOVE)
    }

    fn receive_params(manifest: &MoveManifest) -> (Value, MoveReceiveParams) {
        let params = json!({
            "moveId": MOVE,
            "workspaceId": "workspace",
            "peer": {"engineId": "other", "name": "Studio"},
            "manifest": manifest,
            "idempotencyKey": "receive-1",
        });
        let request = model::typed_params(&params).unwrap();
        (params, request)
    }

    #[test]
    fn target_row_leaves_branch_empty_until_planned_while_status_shows_manifest_branch() {
        let (mut core, directory) = core_with_agent(&[]);
        core.background = Background::inline();
        let (_, request) = receive_params(&manifest());
        let mut row = target_row(&request, core.now_unix());
        assert!(row.branch.is_none());
        row.state = MoveState::Materializing;
        row.repository = Some(directory.to_string_lossy().into_owned());
        stage::save_engine_row(&mut core, &row, json!({}), Vec::new()).unwrap();

        // Status, snapshot and event still report the manifest's branch.
        let query = json!({"moveId": MOVE});
        let Outcome::Reply(listed) = status::status(&core, &query).unwrap() else {
            panic!("status did not reply");
        };
        assert_eq!(listed["moves"][0]["branch"], "feature");
        assert_eq!(status::snapshot(&core).unwrap()[0]["branch"], "feature");
        assert_eq!(status::updated(&row, false).unwrap().1["branch"], "feature");

        // Before the move makes its own branch, cleanup must not touch any worktree.
        assert!(super::super::clean::of(&row).is_none());

        // Once the move records its own branch (before worktree is recorded), cleanup finds it.
        row.branch = Some("soyeht/move/feature/move-one".into());
        assert!(super::super::clean::of(&row).is_some());
        assert_eq!(
            status::updated(&row, false).unwrap().1["branch"],
            "soyeht/move/feature/move-one"
        );
        crate::test_paths::remove_after(core, directory);
    }

    #[test]
    fn repeated_receive_verifies_complete_parts_and_marks_move_received() {
        let (mut core, directory) = core_with_agent(&[]);
        core.background = Background::inline();
        let (conn, _events) = handshaken_connection(&mut core);
        let manifest = manifest();
        let (params, request) = receive_params(&manifest);
        let row = target_row(&request, core.now_unix());
        stage::save_engine_row(&mut core, &row, json!({}), Vec::new()).unwrap();
        let before = core.store.snapshot().unwrap().cursor;

        // Corrupt bytes on disk are dropped by whole-artifact verification and reported missing.
        let kind = MoveArtifactKind::Transcript;
        let folder = stage::store_part(&directory, MOVE, &kind, 0, b"bad").unwrap();
        let held = held_and_verified(&folder, &manifest, true).unwrap();
        assert_eq!(held.missing.len(), 1);
        let still = answer_with(&mut core, &conn, &params, row.clone(), held.missing).unwrap();
        assert_eq!(still["state"], "receiving");
        assert_eq!(still["missing"][0]["indexes"], json!([0]));
        assert_eq!(core.store.snapshot().unwrap().cursor, before);

        // Valid bytes on disk transition the move to `received` and emit `move.updated`.
        stage::store_part(&directory, MOVE, &kind, 0, TRANSCRIPT).unwrap();
        let held = held_and_verified(&folder, &manifest, true).unwrap();
        assert!(held.missing.is_empty());
        let retry = json!({
            "moveId": MOVE,
            "workspaceId": "workspace",
            "peer": {"engineId": "other", "name": "Studio"},
            "manifest": manifest,
            "idempotencyKey": "receive-2",
        });
        let done = answer_with(&mut core, &conn, &retry, row, held.missing).unwrap();
        assert_eq!(done["state"], "received");
        assert_eq!(done["missing"], json!([]));
        let saved = moves::get(&core.store, MOVE).unwrap().unwrap();
        assert_eq!(saved.state, MoveState::Received);
        assert_eq!(core.store.snapshot().unwrap().cursor, before + 1);
        crate::test_paths::remove_after(core, directory);
    }

    #[test]
    fn answer_again_reports_no_missing_parts_when_move_is_already_received() {
        let (mut core, directory) = core_with_agent(&[]);
        let (conn, _events) = handshaken_connection(&mut core);
        let manifest = manifest();
        let (params, request) = receive_params(&manifest);
        let mut row = target_row(&request, core.now_unix());
        row.state = MoveState::Received;
        stage::save_engine_row(&mut core, &row, json!({}), Vec::new()).unwrap();

        let reply = answer_again(&mut core, &conn, &params, &request, row).unwrap();
        assert_eq!(reply["state"], "received");
        assert_eq!(reply["missing"], json!([]));
        crate::test_paths::remove_after(core, directory);
    }
}
