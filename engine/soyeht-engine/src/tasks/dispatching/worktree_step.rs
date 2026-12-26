//! The worktree of a dispatched task, which `wt` creates off the Core lock (ADR 0079).

use super::retry::{self, Step, WorktreeOutcome};
use crate::{
    core::Core,
    errors::{self, Result},
    model,
    offload::{Done, SharedPort},
    tasks::worktree::{PreparedWorktree, WorktreePort},
};
use soyeht_protocol::{RpcError, Task};
use soyeht_store::tasks::DispatchCheckpoint;
use std::{
    path::PathBuf,
    sync::{Arc, Mutex, PoisonError},
};

/// A reserved dispatch whose worktree `wt` creates off the Core lock.
pub(super) struct WorktreeRequest {
    repository: PathBuf,
    branch: String,
    pub(super) reserved: DispatchCheckpoint,
    worktrees: SharedPort<dyn WorktreePort>,
}

impl WorktreeRequest {
    pub(super) fn prepare(&self) -> Result<PreparedWorktree> {
        self.worktrees
            .with(|port| port.prepare(&self.repository, &self.branch))
    }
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
    prepared: Result<PreparedWorktree>,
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

/// The worktree a dispatch still waits for, if its checkpoint is reserved.
pub(super) fn request(
    core: &Core,
    workspace: &str,
    task_id: &str,
) -> Result<Option<WorktreeRequest>> {
    let Some(reserved) = Step::Worktree.waiting(core, workspace, task_id)? else {
        return Ok(None);
    };
    let branch = reserved
        .branch
        .clone()
        .ok_or_else(|| errors::internal("Dispatch checkpoint has no branch"))?;
    Ok(Some(WorktreeRequest {
        repository: PathBuf::from(model::workspace(&core.store, workspace)?.path),
        branch,
        reserved,
        worktrees: core.worktrees.clone(),
    }))
}

/// Records a created worktree unless the dispatch moved on meanwhile. A failure to create it is
/// a failed try of the claim `claimed` (`retry`), and comes back as a client is told of it.
pub(super) fn record(
    core: &mut Core,
    claimed: &Task,
    reserved: DispatchCheckpoint,
    prepared: Result<PreparedWorktree>,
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
    if current.as_ref() != Some(&reserved) {
        return Ok(Ok(None));
    }
    let mut checkpoint = reserved;
    checkpoint.stage = "worktree_created".into();
    checkpoint.worktree_path = Some(prepared.path);
    checkpoint.branch = Some(prepared.branch);
    core.store
        .record_dispatch_checkpoint(workspace, task_id, &checkpoint)
        .map_err(errors::storage)?;
    Ok(Ok(Some(checkpoint)))
}
