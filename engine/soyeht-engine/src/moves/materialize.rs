//! `move.materialize`: the target puts the carried work in a worktree of its own and makes the
//! arrival pane (contract 26, sections 5.2, 5.3, 7.1 and 8.2).
//!
//! The request answers `materializing` at once. The git work runs off the Core lock, through
//! `soyeht_vcs::carry` and `WorktreePort`, in three steps (the commits and the branch, the
//! worktree, the files written in it), and ends the move under the lock: `arrived` with the pane,
//! or `cancelled` with the reason the work was refused for. Each step that makes something
//! records it on the move's row under the lock before the next one starts (the branch after the
//! first, the worktree after the second), so that a cancel, a refusal of the last step, a failure
//! to store the arrival and the recovery of an engine that stopped all remove what was made
//! through the same row (`clean::after_cancel`), whatever became of the pane or the workspace.
//! The carrier sends nothing more to this move until it hears `arrived`.

use super::{
    arrival::{self, Document, Landing},
    artifacts, check, refused_by_target, rules, stage, status,
};
use crate::{
    agents::registry,
    core::Core,
    dispatch::Outcome,
    errors::{self, Result},
    model,
    offload::SharedPort,
    project_trust,
    tasks::worktree::{PreparedWorktree, WorktreePort},
};
use serde_json::Value;
use soyeht_platform::fs::OpenOptionsPrivateExt as _;
use soyeht_protocol::{
    MoveArtifactKind, MoveManifest, MoveMaterializeParams, MoveRefusal, MoveState, MoveStateResult,
    ProjectTrust, method,
};
use soyeht_store::moves::{self, MoveRow};
use soyeht_vcs::carry::{self, BranchPlan};
use std::{
    fs::File,
    io,
    path::{Path, PathBuf},
    sync::Arc,
};

pub(super) fn work_key(move_id: &str, step: &str) -> String {
    format!("move-materialize:{move_id}:{step}")
}

fn answer(state: MoveState) -> Result<Outcome> {
    Ok(Outcome::Reply(model::to_value(&MoveStateResult { state })?))
}

/// `move.materialize`.
pub(super) fn materialize(core: &mut Core, connection: &str, params: &Value) -> Result<Outcome> {
    let request: MoveMaterializeParams = model::typed_params(params)?;
    let mut row = match stage::open_target(
        core,
        connection,
        method::MOVE_MATERIALIZE,
        params,
        &request.move_id,
    )? {
        stage::Opened::Repeated(result) => return Ok(Outcome::Reply(result)),
        stage::Opened::Row(row) => *row,
    };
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
    // A project this machine has: its folder must be trusted, read again, for a day can pass
    // between the sheet and this call. One it does not have is cloned first, and the person's
    // answer is what trusts it.
    let (repository, trust) = match row.workspace_id.clone() {
        Some(workspace_id) => {
            let workspace = model::workspace(&core.store, &workspace_id)?;
            let folder = project_trust::project_trust(&core.store, &workspace.path)?;
            if folder != ProjectTrust::Trusted {
                return Err(refused_by_target(
                    MoveRefusal::FolderNotTrusted,
                    "The folder is not trusted here",
                ));
            }
            // The answer is a parameter and only a person's: the role of the request decides.
            let trust = super::clone::decided(core, connection, request.trust_worktree);
            (Some(PathBuf::from(workspace.path)), trust)
        }
        None => {
            if !super::clone::decided(core, connection, request.trust_worktree) {
                return Err(super::clone::refuse_untrusted());
            }
            (None, true)
        }
    };
    row.state = MoveState::Materializing;
    row.repository = repository
        .as_ref()
        .map(|folder| folder.to_string_lossy().into_owned());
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
    match repository {
        Some(folder) => begin(core, &row, folder, trust)?,
        None => super::clone::begin(core, &row, trust)?,
    }
    Ok(Outcome::Reply(result))
}

/// What the work off the lock needs, copied under it.
struct Job {
    data: PathBuf,
    move_id: String,
    manifest: MoveManifest,
    repository: PathBuf,
    worktrees: SharedPort<dyn WorktreePort>,
}

/// What the first step leaves for the next ones: the carried work, the branch the arrival is on
/// and the conversation.
struct Planned {
    received: carry::Received,
    plan: BranchPlan,
    document: Document,
}

/// Starts a materialization step off the lock, or fails the move if the job cannot be started.
pub(super) fn spawn<T: Send + 'static>(
    core: &mut Core,
    move_id: &str,
    step: &str,
    work: impl FnOnce() -> Result<T> + Send + 'static,
    apply: impl FnOnce(&mut Core, Result<T>) -> Result<()> + Send + 'static,
) -> Result<()> {
    let key = work_key(move_id, step);
    let started = if core.background.accepts(&key) {
        core.spawn_background(key, work, apply)
    } else {
        Err(errors::internal(
            "The materialization step could not be started",
        ))
    };
    match started {
        Ok(()) => Ok(()),
        Err(error) => {
            let Some(row) = materializing(core, move_id)? else {
                return Ok(());
            };
            fail_with(core, row, error)
        }
    }
}

pub(super) fn begin(
    core: &mut Core,
    row: &MoveRow,
    repository: PathBuf,
    trust: bool,
) -> Result<()> {
    let manifest = match errors::required(row.manifest.clone(), "The move has no manifest") {
        Ok(manifest) => manifest,
        Err(error) => return fail_with(core, row.clone(), error),
    };
    let job = Arc::new(Job {
        data: core.directory.clone(),
        move_id: row.move_id.clone(),
        manifest,
        repository,
        worktrees: core.worktrees.clone(),
    });
    let id = row.move_id.clone();
    let step = Arc::clone(&job);
    spawn(
        core,
        &row.move_id,
        "commits",
        move || plan(&step),
        move |core, planned| {
            let Some(mut row) = materializing(core, &id)? else {
                return Ok(());
            };
            let planned = match planned {
                Ok(planned) => planned,
                Err(error) => return fail(core, row, &error),
            };
            // The branch the arrival is on is the plan's from here on, and is what a cancel
            // removes together with the worktree.
            row.branch = Some(planned.plan.name.clone());
            if let Err(error) = record(core, &mut row, "branch") {
                return fail(core, row, &error);
            }
            prepare(core, job, row, planned, trust)
        },
    )
}

/// Checks out the branch of an arrival, whose commits another machine sent.
pub(super) fn checkout(
    worktrees: &SharedPort<dyn WorktreePort>,
    repository: &Path,
    branch: &str,
) -> Result<PreparedWorktree> {
    worktrees.with(|port| port.prepare_received(repository, branch))
}

/// The second step: the worktree.
fn prepare(
    core: &mut Core,
    job: Arc<Job>,
    row: MoveRow,
    planned: Planned,
    trust: bool,
) -> Result<()> {
    let id = row.move_id.clone();
    let (step, name) = (Arc::clone(&job), planned.plan.name.clone());
    spawn(
        core,
        &row.move_id,
        "worktree",
        move || checkout(&step.worktrees, &step.repository, &name),
        move |core, prepared| {
            let Some(mut row) = materializing(core, &id)? else {
                return Ok(());
            };
            let prepared = match prepared {
                Ok(prepared) => prepared,
                Err(error) => return fail(core, row, &error),
            };
            // A stop of the engine between the program making the worktree and this record leaves
            // a worktree the row does not name: the recovery and the cleanup find it by the
            // branch the first step recorded (`clean`).
            row.worktree = Some(prepared.path.clone());
            if let Err(error) = record(core, &mut row, "worktree") {
                return fail(core, row, &error);
            }
            write(core, job, planned, prepared, trust)
        },
    )
}

/// The third step: the files of the work written in the worktree.
fn write(
    core: &mut Core,
    job: Arc<Job>,
    planned: Planned,
    prepared: PreparedWorktree,
    trust: bool,
) -> Result<()> {
    let id = job.move_id.clone();
    let move_id = id.clone();
    let subfolder = job.manifest.subfolder.clone();
    let delay = core.hooks.move_files_delay();
    let directory = core.directory.clone();
    spawn(
        core,
        &move_id,
        "files",
        move || {
            std::thread::sleep(delay);
            let worktree = Path::new(&prepared.path);
            carry::apply(worktree, &rules(), &planned.received).map_err(refusal)?;
            // The work is written: what cannot be looked for is a warning less, not a move lost.
            let lfs = carry::pointers_left(worktree, &rules()).unwrap_or_else(|error| {
                soyeht_platform::log::failure("engine.move_lfs_not_read", &refusal(error));
                None
            });
            Ok(Landing {
                lfs,
                harness: registry::prepare(&directory, &job.manifest.pane.harness)?,
                cwd: cwd_of(&prepared.path, subfolder.as_deref()),
                worktree: prepared.path,
                plan: planned.plan,
                document: planned.document,
            })
        },
        move |core, landed| {
            let Some(row) = materializing(core, &id)? else {
                return Ok(());
            };
            match landed.and_then(|landing| arrival::store(core, row.clone(), landing, trust)) {
                Ok(()) => Ok(()),
                Err(error) => fail(core, row, &error),
            }
        },
    )
}

/// The row of a move that is still materializing. A move that is not was ended meanwhile, and
/// that end removed what the steps had recorded (the engine runs one step of a move at a time,
/// and only the recovery of a stopped engine or the cancel of a finished one ends it).
pub(super) fn materializing(core: &Core, move_id: &str) -> Result<Option<MoveRow>> {
    Ok(moves::get(&core.store, move_id)
        .map_err(errors::storage)?
        .filter(|row| row.state == MoveState::Materializing))
}

/// Keeps what `step` recorded on the row.
fn record(core: &mut Core, row: &mut MoveRow, step: &str) -> Result<()> {
    if core.hooks.fail_move_record(step) {
        return Err(errors::invalid("The move could not be recorded"));
    }
    row.updated_unix = core.now_unix();
    stage::save_engine_row(core, row, serde_json::json!({}), Vec::new())
}

/// Ends the move with the reason `error` gives. What the steps made is removed from the row.
pub(super) fn fail(core: &mut Core, row: MoveRow, error: &errors::Error) -> Result<()> {
    soyeht_platform::log::failure("engine.move_materialize_failed", error);
    stage::cancel_row(core, row, &reason_of(error), None).map(drop)
}

/// Ends the move with the reason `error` gives and returns `error`.
pub(super) fn fail_with(core: &mut Core, row: MoveRow, error: errors::Error) -> Result<()> {
    fail(core, row, &error)?;
    Err(error)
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

fn remove_file(path: &Path) {
    if let Err(error) = std::fs::remove_file(path)
        && error.kind() != io::ErrorKind::NotFound
    {
        soyeht_platform::log::failure("engine.move_bundle_remove_failed", &errors::io(error));
    }
}

/// Puts the parts of `kind` together, in order, into the file `into`, one part at a time.
fn join(folder: &Path, kind: &MoveArtifactKind, parts: u32, into: &Path) -> Result<()> {
    let written = (|| {
        // Owner-only from the moment it exists, not after.
        let mut whole = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .owner_only()
            .open(into)
            .map_err(errors::io)?;
        for index in 0..parts {
            let mut part = File::open(stage::part_path(folder, kind, index)).map_err(errors::io)?;
            io::copy(&mut part, &mut whole).map_err(errors::io)?;
        }
        whole.sync_all().map_err(errors::io)
    })();
    if written.is_err() {
        remove_file(into);
    }
    written
}

/// The first step off the lock: the commits, the check of the paths, the conversation and the
/// branch.
fn plan(job: &Job) -> Result<Planned> {
    let folder = artifacts::directory(&job.data, &job.move_id);
    let rules = rules();
    let manifest = &job.manifest;
    let git = manifest
        .artifacts
        .iter()
        .find(|artifact| artifact.kind == MoveArtifactKind::Git);
    let bundle = folder.join(artifacts::GIT_FILE);
    let bundle = match git {
        Some(artifact) => {
            join(&folder, &artifact.kind, artifact.parts, &bundle)?;
            Some(bundle)
        }
        None => None,
    };
    let received = {
        let result = (|| {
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
            carry::receive(
                &job.repository,
                &rules,
                &job.move_id,
                &carried,
                bundle.as_deref(),
            )
            .map_err(refusal)
        })();
        if let Some(path) = &bundle {
            remove_file(path);
        }
        result?
    };
    carry::check_paths(&job.repository, &rules, &received).map_err(refusal)?;
    let document = document(&folder, manifest)?;
    let plan = carry::plan_branch(&job.repository, &rules, &received).map_err(refusal)?;
    plan.create(&job.repository, &rules, &received)
        .map_err(refusal)?;
    Ok(Planned {
        received,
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
    let bytes = stage::read_whole(folder, artifact)?;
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
            // What the steps recorded before the engine stopped is removed with the move.
            if let Err(error) = stage::cancel_row(core, row, "interrupted", None) {
                soyeht_platform::log::failure("engine.move_reconcile_failed", &error);
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{offload::Background, test_panes::core_with_agent};
    use serde_json::json;

    #[test]
    fn a_materializing_step_that_fails_to_begin_cancels_the_move_and_cleans_its_files() {
        for (move_id, step, clone) in [
            ("move-commits", "commits", false),
            ("move-clone", "clone", true),
        ] {
            let (mut core, directory) = core_with_agent(&[]);
            core.background = Background::inline();
            let mut row = super::super::receive::test_row(move_id);
            row.manifest = Some(super::super::receive::test_manifest(move_id));
            if !clone {
                row.workspace_id = Some("workspace".into());
                row.repository = Some(directory.to_string_lossy().into_owned());
            }
            stage::save_engine_row(&mut core, &row, json!({}), Vec::new()).unwrap();
            let kind = MoveArtifactKind::Transcript;
            let folder = stage::store_part(&directory, move_id, &kind, 0, b"part").unwrap();
            assert!(folder.exists());

            // Without a manifest, or when the background job cannot start, the move must fail.
            core.background.busy(&work_key(move_id, step));
            if clone {
                super::super::clone::begin(&mut core, &row, true).unwrap_err();
            } else {
                begin(&mut core, &row, directory.clone(), false).unwrap_err();
            }
            let saved = moves::get(&core.store, move_id).unwrap().unwrap();
            assert_eq!(saved.state, MoveState::Cancelled, "{move_id}");
            assert_eq!(saved.reason.as_deref(), Some("failed"), "{move_id}");
            assert!(!folder.exists(), "{move_id} left staged files behind");
            crate::test_paths::remove_after(core, directory);
        }
    }

    #[test]
    fn materialize_returns_the_error_when_the_first_step_cannot_start() {
        let (mut core, directory) = core_with_agent(&[]);
        core.background = Background::inline();
        let conn =
            crate::test_panes::connect_as(&mut core, soyeht_protocol::Role::HumanLocal, None);
        let mut row = super::super::receive::test_row("move-fail-start");
        row.state = MoveState::Received;
        row.manifest = Some(super::super::receive::test_manifest("move-fail-start"));
        stage::save_engine_row(&mut core, &row, json!({}), Vec::new()).unwrap();

        core.background.busy(&work_key("move-fail-start", "clone"));
        let params = json!({
            "moveId": "move-fail-start",
            "trustWorktree": true,
            "idempotencyKey": "mat-fail-1",
        });
        let error = materialize(&mut core, &conn, &params)
            .map(drop)
            .unwrap_err();
        assert_eq!(
            errors::kind(&error),
            soyeht_protocol::ErrorKind::InternalError
        );
        let saved = moves::get(&core.store, "move-fail-start").unwrap().unwrap();
        assert_eq!(saved.state, MoveState::Cancelled);
        assert_eq!(saved.reason.as_deref(), Some("failed"));
        crate::test_paths::remove_after(core, directory);
    }

    #[test]
    fn parts_that_cannot_be_joined_leave_no_half_file() {
        let directory = std::env::temp_dir().join(format!("sn-join-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&directory).unwrap();
        let kind = MoveArtifactKind::Git;
        let folder = stage::store_part(&directory, "move-join", &kind, 0, b"partial").unwrap();
        let bundle = folder.join(artifacts::GIT_FILE);
        assert!(join(&folder, &kind, 2, &bundle).is_err());
        assert!(!bundle.exists());
        std::fs::remove_dir_all(&directory).unwrap();
    }
}
