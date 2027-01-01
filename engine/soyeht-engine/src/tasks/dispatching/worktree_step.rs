//! The worktree of a dispatched task, which `wt` creates off the Core lock (ADR 0079).

use super::retry::{self, Step, WorktreeOutcome};
use crate::{
    core::Core,
    errors::{self, Result},
    model,
    offload::{Done, SharedPort},
    ports::StorePort,
    tasks::{
        api, events, next_version,
        worktree::{self, PreparedWorktree, WorktreePort, is_linked_worktree},
    },
};
use serde_json::json;
use soyeht_protocol::{RpcError, Task, TaskWorktree};
use soyeht_store::tasks::DispatchCheckpoint;
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex, PoisonError},
};
use uuid::Uuid;

/// A reserved dispatch whose worktree `wt` creates off the Core lock.
pub(super) struct WorktreeRequest {
    repository: PathBuf,
    branch: String,
    /// Where the task's worktree was when it was last dispatched.
    existing: Option<PathBuf>,
    pub(super) reserved: DispatchCheckpoint,
    worktrees: SharedPort<dyn WorktreePort>,
}

/// The worktree that `wt` created and the folder its pane starts in.
pub(super) struct ReadyWorktree {
    worktree: PreparedWorktree,
    pane_folder: String,
}

impl WorktreeRequest {
    pub(super) fn prepare(&self) -> Result<ReadyWorktree> {
        let existing = (self.existing.as_deref())
            .is_some_and(|folder| is_linked_worktree(&self.repository, folder));
        let worktree = self.worktrees.with(|port| {
            if existing && port.locate(&self.repository, &self.branch)?.is_none() {
                return Err(errors::worktree_unavailable(
                    "Task worktree is on a detached HEAD or another branch; finish any rebase \
                     and switch back to the task branch before dispatching",
                ));
            }
            port.prepare(&self.repository, &self.branch)
        })?;
        let pane_folder = pane_folder(&self.repository, Path::new(&worktree.path));
        Ok(ReadyWorktree {
            worktree,
            pane_folder,
        })
    }
}

/// The folder a pane starts in for `worktree`: when `workspace` is a subfolder of a git
/// repository, that same subfolder inside `worktree` if it exists there, else `worktree` itself.
pub(super) fn pane_folder(workspace: &Path, worktree: &Path) -> String {
    let fallback = worktree.to_string_lossy().into_owned();
    let Ok(workspace) = soyeht_platform::fs::canonicalize(workspace) else {
        return fallback;
    };
    let Some(root) = workspace
        .ancestors()
        .find(|directory| directory.join(".git").exists())
    else {
        return fallback;
    };
    let Ok(relative) = workspace.strip_prefix(root) else {
        return fallback;
    };
    if relative.as_os_str().is_empty() {
        return fallback;
    }
    let candidate = worktree.join(relative);
    if !candidate.is_dir() {
        return fallback;
    }
    let Ok(canonical) = soyeht_platform::fs::canonicalize(&candidate) else {
        return fallback;
    };
    if !canonical.starts_with(worktree::named(worktree)) {
        return fallback;
    }
    canonical.to_str().map_or(fallback, str::to_owned)
}

/// Creates the task's worktree off the Core lock, records it, and continues the dispatch under
/// the lock on a later tick. A dispatch whose last try failed is answered with that failure,
/// whether or not it tries again now (`retry`).
pub(super) fn prepare(core: &mut Core, task: &Task) -> Result<()> {
    let Some(wanted) = request(core, &task.workspace_id, &task.task_id)? else {
        return Ok(());
    };
    let retries = &core.supervisor_retry.dispatch_retries;
    let (due, last) = retries.last(Step::Worktree, task, core.now_ms());
    if due {
        start(core, task, wanted)?;
    }
    last
}

/// Runs one worktree job per attempt of `task`, or joins the one already running, and returns
/// its completion signal (when still running off the lock) and settled outcome handle.
pub(super) fn start(
    core: &mut Core,
    task: &Task,
    wanted: WorktreeRequest,
) -> Result<(Option<Arc<Done>>, WorktreeOutcome)> {
    let job = Step::Worktree.job(task);
    if let Some(done) = core.background.done_of(&job) {
        let outcome = core
            .supervisor_retry
            .dispatch_retries
            .in_flight(task)
            .ok_or_else(|| errors::internal("Running worktree job has no outcome handle"))?;
        return Ok((Some(done), outcome));
    }
    let outcome: WorktreeOutcome = Arc::new(Mutex::new(None));
    core.supervisor_retry
        .dispatch_retries
        .track_in_flight(task, Arc::clone(&outcome));
    let claimed = task.clone();
    let reserved = wanted.reserved.clone();
    let settled = Arc::clone(&outcome);
    // Only a job on a thread of its own has a signal a request can wait for.
    core.background.run_alone(&job);
    if let Err(error) = core.spawn_background(
        job.clone(),
        move || wanted.prepare(),
        move |core, prepared| finish(core, &claimed, reserved, prepared, &settled),
    ) {
        core.supervisor_retry.dispatch_retries.clear_in_flight(task);
        return Err(error);
    }
    Ok((core.background.done_of(&job), outcome))
}

pub(super) fn outcome(outcome: &WorktreeOutcome) -> Result<()> {
    let settled = outcome
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone();
    match settled {
        Some(Ok(())) => Ok(()),
        Some(Err(rpc)) => Err(errors::Error::RecordedRpc(rpc)),
        None => Err(errors::internal("Task worktree creation timed out")),
    }
}

fn set_outcome(outcome: &WorktreeOutcome, value: std::result::Result<(), RpcError>) {
    *outcome.lock().unwrap_or_else(PoisonError::into_inner) = Some(value);
}

fn finish(
    core: &mut Core,
    claimed: &Task,
    reserved: DispatchCheckpoint,
    prepared: Result<ReadyWorktree>,
    outcome: &WorktreeOutcome,
) -> Result<()> {
    let recorded = record(core, claimed, reserved, prepared);
    core.supervisor_retry
        .dispatch_retries
        .clear_in_flight(claimed);
    match recorded {
        Ok(Ok(checkpoint)) => {
            set_outcome(outcome, Ok(()));
            if let Some(checkpoint) = checkpoint {
                let (workspace, task_id) = (&claimed.workspace_id, &claimed.task_id);
                core.advance_task_dispatch(workspace, task_id, checkpoint, None)?;
            }
            Ok(())
        }
        Ok(Err(rpc)) => {
            set_outcome(outcome, Err(rpc));
            // A failed try is on the task already, so the job has nothing to report.
            Ok(())
        }
        Err(error) => {
            let rpc = errors::wire(error);
            set_outcome(outcome, Err(rpc.clone()));
            Err(errors::Error::RecordedRpc(rpc))
        }
    }
}

/// The checkpoint a reservation starts with: in the workspace folder directly when the task
/// asks for no worktree, otherwise waiting for `wt` to create one.
pub(super) fn initial_checkpoint(
    pane: &str,
    task: &Task,
    workspace_path: &str,
) -> DispatchCheckpoint {
    if task.in_workspace == Some(true) {
        return DispatchCheckpoint {
            stage: "worktree_created".into(),
            worktree_path: Some(workspace_path.into()),
            branch: None,
            pane_id: Some(pane.into()),
        };
    }
    reserved_checkpoint(pane, task)
}

pub(super) fn reserved_checkpoint(pane: &str, task: &Task) -> DispatchCheckpoint {
    let branch = task
        .worktree
        .as_ref()
        .map(|worktree| worktree.branch.clone())
        .unwrap_or_else(|| worktree::task_branch(&task.workspace_id, &task.task_id));
    DispatchCheckpoint {
        stage: "reserved".into(),
        worktree_path: None,
        branch: Some(branch),
        pane_id: Some(pane.into()),
    }
}

/// The worktree a dispatch still waits for, if its checkpoint is reserved.
pub(super) fn request(
    core: &Core,
    workspace: &str,
    task_id: &str,
) -> Result<Option<WorktreeRequest>> {
    let Some(reserved) = Step::Worktree.waiting(core, workspace, task_id)? else {
        return Ok(None);
    };
    if api::task(&core.store, workspace, task_id)?.owner_pane_id != reserved.pane_id {
        return Ok(None); // taken back: `unowned` ends it
    }
    let branch = reserved
        .branch
        .clone()
        .ok_or_else(|| errors::internal("Dispatch checkpoint has no branch"))?;
    let existing = api::task(&core.store, workspace, task_id)?
        .worktree
        .filter(|wt| wt.branch == branch)
        .map(|wt| PathBuf::from(wt.path));
    Ok(Some(WorktreeRequest {
        repository: PathBuf::from(model::workspace(&core.store, workspace)?.path),
        branch,
        existing,
        reserved,
        worktrees: core.worktrees.clone(),
    }))
}

/// Records a created worktree on the task as soon as it exists, and advances the checkpoint
/// unless the dispatch moved on meanwhile. A failure to create it is a failed try of the claim
/// `claimed` (`retry`), and comes back as a client is told of it.
pub(super) fn record(
    core: &mut Core,
    claimed: &Task,
    reserved: DispatchCheckpoint,
    prepared: Result<ReadyWorktree>,
) -> Result<std::result::Result<Option<DispatchCheckpoint>, RpcError>> {
    let prepared = match prepared {
        Ok(prepared) => prepared,
        Err(error) => return retry::failed(core, Step::Worktree, claimed, error).map(Err),
    };
    retry::succeeded(core, Step::Worktree, claimed);
    let (workspace, task_id) = (&claimed.workspace_id, &claimed.task_id);
    let current = core
        .store
        .dispatch_checkpoint(workspace, task_id)
        .map_err(errors::storage)?;
    let worktree = TaskWorktree {
        path: prepared.worktree.path,
        branch: prepared.worktree.branch,
    };
    let still_reserved = current.as_ref() == Some(&reserved);
    let checkpoint = still_reserved.then(|| DispatchCheckpoint {
        stage: "worktree_created".into(),
        worktree_path: Some(prepared.pane_folder),
        branch: Some(worktree.branch.clone()),
        ..reserved
    });
    let task = api::task(&core.store, workspace, task_id)?;
    let record_task = if still_reserved {
        task.worktree.as_ref() != Some(&worktree)
    } else {
        task.worktree.is_none()
    };
    if !record_task && checkpoint.is_none() {
        return Ok(Ok(None));
    }
    let updated_task = if record_task {
        let mut updated = task.clone();
        updated.version = next_version(&updated)?;
        updated.worktree = Some(worktree);
        Some((task.version, updated))
    } else {
        None
    };
    persist_worktree_checkpoint(
        core,
        workspace,
        task_id,
        "task-worktree-recorded",
        updated_task,
        checkpoint.as_ref(),
    )?;
    Ok(Ok(checkpoint))
}

pub(super) fn persist_worktree_checkpoint(
    core: &mut Core,
    workspace: &str,
    task_id: &str,
    action: &str,
    updated_task: Option<(u32, Task)>,
    checkpoint: Option<&DispatchCheckpoint>,
) -> Result<()> {
    let mutation = StorePort::mutate(
        &mut core.store,
        "engine-dispatch",
        &Uuid::new_v4().to_string(),
        action,
        |change| {
            let mut published = Vec::new();
            if let Some((expected_version, updated)) = &updated_task {
                change.replace_task(updated, *expected_version)?;
                published.push(events::updated(updated));
            }
            if let Some(checkpoint) = checkpoint {
                change.save_dispatch_checkpoint(workspace, task_id, checkpoint)?;
            }
            Ok((json!({}), published))
        },
    )
    .map_err(errors::storage)?;
    core.publish(&mutation.events)
}
