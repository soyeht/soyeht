//! The worktree of a dispatched task, which `wt` creates off the Core lock (ADR 0079).

use crate::{
    core::Core,
    errors::{self, Result},
    model,
    offload::SharedPort,
    tasks::worktree::{PreparedWorktree, WorktreePort},
};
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

/// Creates the task's worktree off the Core lock, records it,
/// and continues the dispatch under the lock on a later tick.
pub(super) fn prepare(core: &mut Core, workspace: &str, task_id: &str) -> Result<()> {
    let Some(wanted) = request(core, workspace, task_id)? else {
        return Ok(());
    };
    let (workspace, task_id) = (workspace.to_owned(), task_id.to_owned());
    let reserved = wanted.reserved.clone();
    core.spawn_background(
        format!("task_dispatch:{workspace}:{task_id}"),
        move || wanted.prepare(),
        move |core, prepared| match record(core, &workspace, &task_id, reserved, prepared?)? {
            Some(checkpoint) => core.advance_task_dispatch(&workspace, &task_id, checkpoint, None),
            None => Ok(()),
        },
    )
}

/// The worktree a dispatch still waits for, if its checkpoint is reserved.
pub(super) fn request(
    core: &Core,
    workspace: &str,
    task_id: &str,
) -> Result<Option<WorktreeRequest>> {
    let Some(reserved) = core
        .store
        .dispatch_checkpoint(workspace, task_id)
        .map_err(errors::storage)?
        .filter(|checkpoint| checkpoint.stage == "reserved")
    else {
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

/// Records a created worktree unless the dispatch moved on meanwhile.
pub(super) fn record(
    core: &mut Core,
    workspace: &str,
    task_id: &str,
    reserved: DispatchCheckpoint,
    prepared: PreparedWorktree,
) -> Result<Option<DispatchCheckpoint>> {
    let current = core
        .store
        .dispatch_checkpoint(workspace, task_id)
        .map_err(errors::storage)?;
    if current.as_ref() != Some(&reserved) {
        return Ok(None);
    }
    let mut checkpoint = reserved;
    checkpoint.stage = "worktree_created".into();
    checkpoint.worktree_path = Some(prepared.path);
    checkpoint.branch = Some(prepared.branch);
    core.store
        .record_dispatch_checkpoint(workspace, task_id, &checkpoint)
        .map_err(errors::storage)?;
    Ok(Some(checkpoint))
}
