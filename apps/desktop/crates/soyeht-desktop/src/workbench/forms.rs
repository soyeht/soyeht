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
        if let Some(pane_id) = crate::loop_form::answered(&mut self.panes, &self.state, event) {
            if self
                .menus
                .is_open(&crate::open_menu::Menu::Loop(pane_id.to_owned()))
            {
                self.close_menu(cx);
            } else {
                cx.notify();
            }
        }
        match event {
            Event::SkillCreated { ticket } => self.skill_created(*ticket, cx),
            Event::OpenFailed { ticket } => self.skill_create_failed(*ticket),
            Event::Disconnected(_) | Event::Connected(_) => {
                if let Some(form) = self.prefs.skill_form.as_mut() {
                    form.submitting = None;
                }
            }
            _ => {}
        }
    }
}
