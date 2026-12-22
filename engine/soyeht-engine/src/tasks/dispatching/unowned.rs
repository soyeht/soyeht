//! A dispatch whose task was taken back before its pane had the first prompt.

use crate::{
    core::Core,
    errors::{self, Result},
};
use soyeht_store::tasks::DispatchCheckpoint;

impl Core {
    /// Ends the dispatch of a task that its pane `pane_id` no longer owns: the task was moved, or
    /// the pane was closed. The row goes to its last stage, so the task is never handed to that
    /// pane. A pane still open that never ran starts here as an ordinary one: the row kept it out
    /// of the reconciliation of the link, and nothing else would start it.
    pub(super) fn end_unowned_dispatch(
        &mut self,
        workspace: &str,
        task_id: &str,
        pane_id: &str,
        mut checkpoint: DispatchCheckpoint,
    ) -> Result<()> {
        checkpoint.stage = "prompt_accepted".into();
        self.store
            .record_dispatch_checkpoint(workspace, task_id, &checkpoint)
            .map_err(errors::storage)?;
        let open = self
            .panes
            .get(pane_id)
            .is_some_and(|pane| !pane.stored.closed);
        // With no link, the reconciliation of the next one starts it: the row is done.
        if open
            && self.ptyd.is_some()
            && self.pane(pane_id)?.stored.instance_id.is_none()
            && self.agent_state(pane_id)?.session_id.is_none()
        {
            let begun = self.spawn(pane_id);
            self.spawn_begun(pane_id, begun);
        }
        Ok(())
    }
}
