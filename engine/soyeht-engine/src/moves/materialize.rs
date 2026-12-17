//! `move.materialize`: the target puts the carried work in a worktree of its own and makes the
//! arrival pane (contract 26, sections 5.2, 5.3, 7.1 and 8.2).
//!
//! The request answers `materializing` at once. The git work runs off the Core lock, through
//! `soyeht_vcs::carry` and `WorktreePort`, and ends the move under the lock: `arrived` with the
//! pane, or `cancelled` with the reason the work was refused for. A refused arrival leaves no
//! worktree behind. The carrier sends nothing more to this move until it hears `arrived`.

use super::{
    arrival::{self, Document, Landing},
    artifacts, check, refused_by_target, rules, stage, status,
};
use crate::{
    core::Core,
    dispatch::Outcome,
    errors::{self, Result},
    model, project_trust,
    tasks::worktree::WorktreePort,
};
use serde_json::Value;
use soyeht_platform::fs::{WriteMode, write_atomic};
use soyeht_protocol::{
    MoveArtifactKind, MoveManifest, MoveMaterializeParams, MoveRefusal, MoveState, MoveStateResult,
    ProjectTrust, method,
};
use soyeht_store::moves::{self, MoveRow};
use soyeht_vcs::carry;
use std::{
    fs::File,
    io::{BufReader, Read as _},
    path::{Path, PathBuf},
};

fn work_key(move_id: &str) -> String {
    format!("move-materialize:{move_id}")
}

fn answer(state: MoveState) -> Result<Outcome> {
    Ok(Outcome::Reply(model::to_value(&MoveStateResult { state })?))
}

/// `move.materialize`.
pub(super) fn materialize(core: &mut Core, connection: &str, params: &Value) -> Result<Outcome> {
    let request: MoveMaterializeParams = model::typed_params(params)?;
    if let Some(result) = core.repeated_mutation(connection, method::MOVE_MATERIALIZE, params)? {
        return Ok(Outcome::Reply(result));
    }
    let mut row = moves::get(&core.store, &request.move_id)
        .map_err(errors::storage)?
        .filter(|row| row.side == soyeht_protocol::MoveSide::Target)
        .ok_or_else(|| errors::not_found("Move not found"))?;
    match row.state {
        MoveState::Received => {}
        // The work is running, or the engine stopped while it ran and `reconcile` has not
        // looked yet: a request for the same move is the same step.
        MoveState::Materializing => return answer(MoveState::Materializing),
        MoveState::Arrived | MoveState::Starting | MoveState::Started => {
            return answer(row.state);
        }
        MoveState::Receiving => {
            return Err(errors::invalid("The move still lacks parts"));
        }
        _ => return Err(errors::not_found("Move not found")),
    }
    let workspace = model::workspace(
        &core.store,
        &errors::required(row.workspace_id.clone(), "The move has no workspace")?,
    )?;
    // A day can pass between the sheet and this call: the trust of the folder is read again.
    let folder = project_trust::project_trust(&core.store, &workspace.path)?;
    if folder != ProjectTrust::Trusted {
        return Err(refused_by_target(
            MoveRefusal::FolderNotTrusted,
            "The folder is not trusted here",
        ));
    }
    // The answer is a parameter and only a person's: the role of the request decides.
    let trust =
        request.trust_worktree == Some(true) && core.authorize_project_trust(connection).is_ok();
    row.state = MoveState::Materializing;
    row.updated_unix = core.now_unix();
    let result = model::to_value(&MoveStateResult {
        state: MoveState::Materializing,
    })?;
    let event = status::updated(&row, false)?;
    stage::save_row(
        core,
        (connection, method::MOVE_MATERIALIZE, params),
        &row,
        result.clone(),
        vec![event],
    )?;
    begin(core, &row, PathBuf::from(workspace.path), trust)?;
    Ok(Outcome::Reply(result))
}

/// What the work off the lock needs, copied under it.
struct Job {
    data: PathBuf,
    move_id: String,
    manifest: MoveManifest,
    repository: PathBuf,
    worktrees: crate::offload::SharedPort<dyn WorktreePort>,
}

fn begin(core: &mut Core, row: &MoveRow, repository: PathBuf, trust: bool) -> Result<()> {
    let job = Job {
        data: core.directory.clone(),
        move_id: row.move_id.clone(),
        manifest: errors::required(row.manifest.clone(), "The move has no manifest")?,
        repository,
        worktrees: core.worktrees.clone(),
    };
    let id = row.move_id.clone();
    core.spawn_background(
        work_key(&id),
        move || land(&job),
        move |core, landed| finish(core, &id, landed, trust),
    )
}

/// Ends the work under the lock: the arrival, or the end of the move with its reason.
fn finish(core: &mut Core, move_id: &str, landed: Result<Landing>, trust: bool) -> Result<()> {
    let row = moves::get(&core.store, move_id)
        .map_err(errors::storage)?
        .filter(|row| row.state == MoveState::Materializing);
    let Some(row) = row else {
        // Cancelled while it ran: what the work made is the business of the cancel, which
        // could not know it, so the worktree is left to `move.worktree.clean`.
        return Ok(());
    };
    match landed.and_then(|landing| arrival::store(core, row.clone(), landing, trust)) {
        Ok(()) => Ok(()),
        Err(error) => {
            soyeht_platform::log::failure("engine.move_materialize_failed", &error);
            stage::cancel_row(core, row, &reason_of(&error), None).map(drop)
        }
    }
}

/// The reason a step that failed gives the move: the refusal's own, or `failed`.
fn reason_of(error: &errors::Error) -> String {
    match error {
        errors::Error::RecordedRpc(rpc) => rpc
            .data
            .move_reason
            .as_ref()
            .map_or_else(|| "failed".to_owned(), errors::wire_name),
        _ => "failed".to_owned(),
    }
}

/// What a refusal of `soyeht_vcs::carry` says to the carrier.
fn refusal(error: carry::Error) -> errors::Error {
    match error {
        carry::Error::UnsafePath(_) => refused_by_target(
            MoveRefusal::UnsafePath,
            "A path of the move is not safe here",
        ),
        carry::Error::BaseMissing | carry::Error::BuildsOnNothing => refused_by_target(
            MoveRefusal::BaseMissing,
            "The commits the branch builds on are not here",
        ),
        carry::Error::Refused(carry::Refusal::TooLarge { .. }) => {
            refused_by_target(MoveRefusal::TooLarge, "The move is too large")
        }
        carry::Error::BundleInvalid | carry::Error::ManifestInvalid => {
            errors::invalid("The move's git artifact is not what its manifest says")
        }
        other => check::failure(other),
    }
}

/// Puts the parts of `kind` together, in order, into the file `into`.
fn join(folder: &Path, kind: &MoveArtifactKind, parts: u32, into: &Path) -> Result<()> {
    let mut whole = Vec::new();
    for index in 0..parts {
        let part = folder.join(format!("{}.{index}.part", errors::wire_name(kind)));
        let file = File::open(part).map_err(errors::io)?;
        BufReader::new(file)
            .read_to_end(&mut whole)
            .map_err(errors::io)?;
    }
    write_atomic(into, &whole, WriteMode::OwnerOnly).map_err(errors::io)
}

/// The work off the lock: the commits, the branch, the worktree and what is written in it, and
/// the conversation read from its parts.
fn land(job: &Job) -> Result<Landing> {
    let folder = artifacts::directory(&job.data, &job.move_id);
    let rules = rules();
    let manifest = &job.manifest;
    let git = manifest
        .artifacts
        .iter()
        .find(|artifact| artifact.kind == MoveArtifactKind::Git);
    let bundle = folder.join("git.bundle");
    let bundle = match git {
        Some(artifact) => {
            join(&folder, &artifact.kind, artifact.parts, &bundle)?;
            Some(bundle)
        }
        None => None,
    };
    let (staged, work) = match &bundle {
        Some(path) => carry::carried_work(path, &rules, &job.move_id).map_err(refusal)?,
        None => (None, None),
    };
    let carried = carry::Manifest {
        branch: manifest.branch.clone(),
        head: manifest.head.clone(),
        staged,
        work,
    };
    let received = carry::receive(
        &job.repository,
        &rules,
        &job.move_id,
        &carried,
        bundle.as_deref(),
    )
    .map_err(refusal)?;
    carry::check_paths(&job.repository, &rules, &received).map_err(refusal)?;
    let document = document(&folder, manifest)?;
    let plan = carry::plan_branch(&job.repository, &rules, &received).map_err(refusal)?;
    plan.create(&job.repository, &rules, &received)
        .map_err(refusal)?;
    let prepared = job
        .worktrees
        .with(|port| port.prepare(&job.repository, &plan.name))?;
    if let Err(error) = carry::apply(Path::new(&prepared.path), &rules, &received).map_err(refusal)
    {
        let cleaned = job
            .worktrees
            .with(|port| port.clean(&job.repository, Path::new(&prepared.path), &prepared.branch));
        if let Err(failure) = cleaned {
            soyeht_platform::log::failure("engine.move_worktree_not_cleaned", &failure);
        }
        return Err(error);
    }
    let cwd = cwd_of(&prepared.path, manifest.subfolder.as_deref());
    Ok(Landing {
        worktree: prepared.path,
        cwd,
        plan,
        document,
    })
}

/// The folder the pane works in: the subfolder the source worked in, when there is one and it
/// exists in the worktree, else the worktree.
fn cwd_of(worktree: &str, subfolder: Option<&str>) -> String {
    let Some(subfolder) = subfolder.filter(|subfolder| !subfolder.is_empty()) else {
        return worktree.to_owned();
    };
    let inside = Path::new(worktree).join(subfolder);
    if inside.is_dir() {
        inside.to_string_lossy().into_owned()
    } else {
        worktree.to_owned()
    }
}

/// The transcript artifact, from the parts the target holds.
fn document(folder: &Path, manifest: &MoveManifest) -> Result<Document> {
    let artifact = manifest
        .artifacts
        .iter()
        .find(|artifact| artifact.kind == MoveArtifactKind::Transcript)
        .ok_or_else(|| errors::invalid("The move has no transcript"))?;
    let mut bytes = Vec::new();
    for index in 0..artifact.parts {
        let part = folder.join(format!("transcript.{index}.part"));
        let mut file = File::open(part).map_err(errors::io)?;
        file.read_to_end(&mut bytes).map_err(errors::io)?;
    }
    Document::parse(&bytes)
}

/// A move that was materializing when the engine stopped has no work running: it ends
/// `cancelled` with the reason `interrupted`, and the carrier is told so (contract 26, section
/// 8.2).
pub(super) fn reconcile(core: &mut Core) -> Result<()> {
    for row in moves::open(&core.store).map_err(errors::storage)? {
        if row.side != soyeht_protocol::MoveSide::Target {
            continue;
        }
        if row.state == MoveState::Materializing {
            stage::cancel_row(core, row, "interrupted", None)?;
        }
    }
    Ok(())
}
