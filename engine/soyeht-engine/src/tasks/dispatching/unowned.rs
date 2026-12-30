//! A dispatch whose task was taken back before its pane had the first prompt.

use super::worktree_step::persist_worktree_checkpoint;
use crate::{
    core::Core,
    errors::{self, Result},
    tasks::{api, next_version},
};
use soyeht_protocol::{Task, TaskWorktree};
use soyeht_store::tasks::DispatchCheckpoint;
use std::path::PathBuf;

/// Ends the dispatch of a task that its pane `pane_id` no longer owns: the task was moved, or the
/// pane was closed. The row goes to its last stage, so the task is never handed to that pane. A
/// pane that the dispatch made and that did nothing closes: it was only for the task. One that never
/// ran and holds a message of a person starts here as an ordinary one: the row kept it out of the
/// reconciliation of the link, and nothing else would start it.
///
/// An engine that stopped while it made the folder of the task never recorded it: git is asked for
/// it once, so that it can be cleaned, and the row ends with the answer.
pub(super) fn end(
    core: &mut Core,
    workspace: &str,
    task_id: &str,
    pane_id: &str,
    checkpoint: DispatchCheckpoint,
) -> Result<()> {
    let recorded = api::task(&core.store, workspace, task_id)?.worktree;
    let branch = checkpoint.branch.clone().filter(|_| recorded.is_none());
    // A folder that is being made now is recorded by the job that makes it.
    let making = format!("task_dispatch:{workspace}:{task_id}:");
    let asks = checkpoint.stage == "reserved" && !core.background.any_under(&making);
    let Some(branch) = branch.filter(|_| asks) else {
        return finish(core, workspace, task_id, pane_id, &checkpoint, None);
    };
    let Some(repository) = core
        .store
        .workspace(workspace)
        .map_err(errors::storage)?
        .map(|workspace| PathBuf::from(workspace.path))
    else {
        return finish(core, workspace, task_id, pane_id, &checkpoint, None);
    };
    let worktrees = core.worktrees.clone();
    let job = format!("task_unowned_worktree:{workspace}:{task_id}");
    let [workspace, task_id, pane_id] = [workspace, task_id, pane_id].map(str::to_owned);
    let reserved = branch.clone();
    core.background.run_alone(&job);
    core.spawn_background(
        job,
        move || worktrees.with(|port| port.locate(&repository, &reserved)),
        move |core, located| {
            let (path, failed) = match located {
                Ok(path) => (path, Ok(())),
                Err(error) => (None, Err(error)),
            };
            // ignored: a path that is not UTF-8 cannot be recorded
            let path = path.and_then(|path| path.into_os_string().into_string().ok());
            let found = path.map(|path| TaskWorktree { path, branch });
            finish(core, &workspace, &task_id, &pane_id, &checkpoint, found)?;
            failed
        },
    )
}

/// Closes or starts the pane `pane_id` when the unfinished dispatch of `task` made it.
pub(in crate::tasks) fn release_pane_of_taken_back(
    core: &mut Core,
    task: &Task,
    pane_id: &str,
) -> Result<()> {
    let row = core
        .store
        .dispatch_checkpoint(&task.workspace_id, &task.task_id)
        .map_err(errors::storage)?;
    let waits = row.is_some_and(|row| {
        row.stage != "prompt_accepted" && row.pane_id.as_deref() == Some(pane_id)
    });
    if waits {
        release_pane(core, pane_id)?;
    }
    Ok(())
}

/// Closes a pane that did nothing, and starts one that never ran and holds a message of a person.
fn release_pane(core: &mut Core, pane_id: &str) -> Result<()> {
    let open = core
        .panes
        .get(pane_id)
        .is_some_and(|pane| !pane.stored.closed);
    if open && super::retry::made_for_the_task(core, pane_id)? {
        core.close_agent(pane_id, "Task was moved before its pane started", None)?;
    } else if open
        // With no link, the reconciliation of the next one starts it: the row is done.
        && core.ptyd.is_some()
        && core.pane(pane_id)?.stored.instance_id.is_none()
        && core.agent_state(pane_id)?.session_id.is_none()
    {
        let begun = core.spawn(pane_id);
        core.spawn_begun(pane_id, begun);
    }
    Ok(())
}

/// Closes or starts the pane, unless it has the task again, then ends the row that is still
/// `expected` and records the folder that was `found` on a task that has none.
fn finish(
    core: &mut Core,
    workspace: &str,
    task_id: &str,
    pane_id: &str,
    expected: &DispatchCheckpoint,
    found: Option<TaskWorktree>,
) -> Result<()> {
    let task = api::task(&core.store, workspace, task_id)?;
    if task.owner_pane_id.as_deref() == Some(pane_id) {
        return Ok(());
    }
    release_pane(core, pane_id)?;
    let row = core.store.dispatch_checkpoint(workspace, task_id);
    if row.map_err(errors::storage)?.as_ref() != Some(expected) {
        // The task was dispatched again meanwhile, to another pane.
        return Ok(());
    }
    let retries = &mut core.supervisor_retry.dispatch_retries;
    retries.ended(workspace, task_id);
    let ended = DispatchCheckpoint {
        stage: "prompt_accepted".into(),
        ..expected.clone()
    };
    let Some(found) = found.filter(|_| task.worktree.is_none()) else {
        return core
            .store
            .record_dispatch_checkpoint(workspace, task_id, &ended)
            .map_err(errors::storage);
    };
    let recorded = Task {
        version: next_version(&task)?,
        worktree: Some(found),
        ..task
    };
    persist_worktree_checkpoint(
        core,
        workspace,
        task_id,
        "task-unowned-worktree-recorded",
        Some((task.version, recorded)),
        Some(&ended),
    )
}
