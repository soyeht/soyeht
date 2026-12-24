//! The worktree of a dispatched task, which `wt` creates off the Core lock (ADR 0079).

use super::retry::{self, Step};
use crate::{
    core::Core,
    errors::{self, Result},
    model,
    offload::SharedPort,
    tasks::worktree::{PreparedWorktree, WorktreePort},
};
use soyeht_protocol::Task;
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

impl Core {
    /// Creates the task's worktree off the Core lock, records it, and continues the dispatch under
    /// the lock on a later tick. A dispatch whose last try failed is answered with that failure,
    /// whether or not it tries again now (`retry`).
    pub(super) fn prepare_dispatch_worktree(&mut self, task: &Task) -> Result<()> {
        let Some(request) = self.worktree_request(&task.workspace_id, &task.task_id)? else {
            return Ok(());
        };
        let job = Step::Worktree.job(task);
        let retries = &self.supervisor_retry.dispatch_retries;
        let (due, last) = retries.last(&job, self.now_ms());
        if due {
            let claimed = task.clone();
            let reserved = request.reserved.clone();
            self.spawn_background(
                job,
                move || request.prepare(),
                move |core, prepared| match core.record_worktree(&claimed, reserved, prepared)? {
                    Some(checkpoint) => {
                        let (workspace, task_id) = (&claimed.workspace_id, &claimed.task_id);
                        core.advance_task_dispatch(workspace, task_id, checkpoint, None)
                    }
                    None => Ok(()),
                },
            )?;
        }
        last
    }

    /// The worktree a dispatch still waits for, if its checkpoint is reserved.
    pub(super) fn worktree_request(
        &self,
        workspace: &str,
        task_id: &str,
    ) -> Result<Option<WorktreeRequest>> {
        let Some(reserved) = self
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
            repository: PathBuf::from(model::workspace(&self.store, workspace)?.path),
            branch,
            reserved,
            worktrees: self.worktrees.clone(),
        }))
    }

    /// Records a created worktree unless the dispatch moved on meanwhile. A failure to create it is
    /// a failed try of the claim `claimed` (`retry`), and the caller is told of it.
    pub(super) fn record_worktree(
        &mut self,
        claimed: &Task,
        reserved: DispatchCheckpoint,
        prepared: Result<PreparedWorktree>,
    ) -> Result<Option<DispatchCheckpoint>> {
        let prepared = match prepared {
            Ok(prepared) => prepared,
            Err(error) => {
                let told = retry::failed(self, Step::Worktree, claimed, error)?;
                return Err(errors::Error::RecordedRpc(told));
            }
        };
        retry::succeeded(self, Step::Worktree, claimed);
        let (workspace, task_id) = (&claimed.workspace_id, &claimed.task_id);
        let current = self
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
        self.store
            .record_dispatch_checkpoint(workspace, task_id, &checkpoint)
            .map_err(errors::storage)?;
        Ok(Some(checkpoint))
    }
}
