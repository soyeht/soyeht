//! A dispatch whose task was taken back before its pane had the first prompt.

use crate::{
    core::Core,
    errors::{self, Result},
};
use soyeht_store::tasks::DispatchCheckpoint;

/// Ends the dispatch of a task that its pane `pane_id` no longer owns: the task was moved, or the
/// pane was closed. The row goes to its last stage, so the task is never handed to that pane. A
/// pane that the dispatch made and that did nothing closes: it was only for the task. One that never
/// ran and holds a message of a person starts here as an ordinary one: the row kept it out of the
/// reconciliation of the link, and nothing else would start it.
pub(super) fn end(
    core: &mut Core,
    workspace: &str,
    task_id: &str,
    pane_id: &str,
    mut checkpoint: DispatchCheckpoint,
) -> Result<()> {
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
    let retries = &mut core.supervisor_retry.dispatch_retries;
    retries.ended(workspace, task_id);
    checkpoint.stage = "prompt_accepted".into();
    core.store
        .record_dispatch_checkpoint(workspace, task_id, &checkpoint)
        .map_err(errors::storage)?;
    Ok(())
}
