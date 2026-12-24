//! The worktree of a dispatched task, which `wt` creates off the Core lock (ADR 0079).

use super::retry::{self, Step};
use crate::{
    core::Core,
    errors::{self, Result},
    model,
    offload::SharedPort,
    tasks::worktree::{PreparedWorktree, WorktreePort},
};
use soyeht_protocol::{RpcError, Task};
use soyeht_store::tasks::DispatchCheckpoint;
use std::path::PathBuf;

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
        let claimed = task.clone();
        let reserved = wanted.reserved.clone();
        core.spawn_background(
            Step::Worktree.job(task),
            move || wanted.prepare(),
            move |core, prepared| match record(core, &claimed, reserved, prepared)? {
                Ok(Some(checkpoint)) => {
                    let (workspace, task_id) = (&claimed.workspace_id, &claimed.task_id);
                    core.advance_task_dispatch(workspace, task_id, checkpoint, None)
                }
                // The failed try is settled: the task says so, and the job has nothing to report.
                Ok(None) | Err(_) => Ok(()),
            },
        )?;
    }
    last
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
