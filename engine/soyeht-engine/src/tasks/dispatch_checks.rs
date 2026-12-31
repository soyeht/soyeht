//! What a dispatch checks before it reserves anything: no process, no store write. `task.dispatch`
//! runs it, and so does `task.create` with `dispatch` on the task it is about to store, so a
//! refusal leaves no task behind (contract 03, R24).

use super::dispatching::required_harness;
use crate::{
    agents::mode_ceiling::ModeCeiling,
    core::Core,
    errors::{self, Result},
    model,
};
use soyeht_protocol::{Actor, Task, TaskExecutor, TaskState};

/// Every check of a dispatch, in the order a person would meet them: what the task allows, then
/// what the preset resolves to and the ceiling puts on it. Returns the preset the pane takes and
/// the ceiling of its dispatcher.
pub(super) fn preflight(
    core: &Core,
    actor: &Actor,
    task: &Task,
    requested: &TaskExecutor,
) -> Result<(TaskExecutor, Option<ModeCeiling>)> {
    core.require_person_for_full_access(&actor.role, [requested.permission_mode.as_deref()])?;
    ensure_dependencies_closed(core, task)?;
    ensure_dispatchable(core, task)?;
    let mut preset = core.resolve_new_preset(requested)?;
    let ceiling = core.cap_preset_mode(actor, &mut preset)?;
    // The mode the executor takes from its dispatcher is full access only if the
    // dispatcher is in full access, which is a person's decision to give, not an agent's.
    core.require_person_for_full_access(&actor.role, [preset.permission_mode.as_deref()])?;
    required_harness(&preset)?;
    model::workspace(&core.store, &task.workspace_id)?;
    Ok((preset, ceiling))
}

/// A task a dispatch may take: no owner, not blocked, still to do or back in review.
fn ensure_dispatchable(core: &Core, task: &Task) -> Result<()> {
    if task.owner_pane_id.is_some() {
        return Err(errors::task_has_owner("Task is unavailable for dispatch"));
    }
    if core
        .supervisor_retry
        .dispatch_retries
        .is_cleaning(&task.workspace_id, &task.task_id)
    {
        return Err(errors::worktree_unavailable(
            "Task worktree cleanup is in progress",
        ));
    }
    if task.blocking.is_some() {
        return Err(errors::transition_refused(
            "Blocked task cannot be dispatched",
        ));
    }
    if !matches!(task.state, TaskState::Todo | TaskState::InReview) {
        return Err(errors::transition_refused(
            "Task state cannot be dispatched",
        ));
    }
    Ok(())
}

/// The preset a created task dispatches with: its own, else the workspace default.
pub(super) fn dispatch_preset(task: &Task) -> TaskExecutor {
    task.executor.clone().unwrap_or(TaskExecutor {
        workspace_default: true,
        harness: None,
        model: None,
        effort: None,
        permission_mode: None,
    })
}

fn ensure_dependencies_closed(core: &Core, task: &Task) -> Result<()> {
    for dependency in &task.dependencies {
        let dependency = super::api::task(&core.store, &task.workspace_id, dependency)?;
        if dependency.state != TaskState::Completed {
            return Err(errors::dependency_open("Task has an open dependency"));
        }
    }
    Ok(())
}
