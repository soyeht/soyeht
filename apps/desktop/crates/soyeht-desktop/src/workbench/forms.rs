//! The forms that stay open, with what was typed in them, until the engine has taken it.

use super::Workbench;
use crate::destination::Destination;
use gpui::Context;
use soyeht_client::Event;

impl Workbench {
    /// Closes the form `event` answers, or gives it back to be sent again.
    pub(super) fn tell_waiting_forms(&mut self, event: &Event, cx: &mut Context<Self>) {
        if self.tasks_ui.answered(event) && self.destination == Destination::Tasks {
            self.close_new_task(cx);
        }
        match event {
            Event::LoopSet {
                pane_id, ticket, ..
            } => self.loop_applied(pane_id, *ticket, cx),
            Event::SkillCreated { ticket } => self.skill_created(*ticket, cx),
            Event::OpenFailed { ticket } => {
                self.loop_apply_failed(*ticket);
                self.skill_create_failed(*ticket);
            }
            Event::Disconnected(_) | Event::Connected(_) => {
                if let Some(form) = self.prefs.skill_form.as_mut() {
                    form.submitting = None;
                }
                self.panes.clear_loop_submitting();
            }
            _ => {}
        }
    }
}
