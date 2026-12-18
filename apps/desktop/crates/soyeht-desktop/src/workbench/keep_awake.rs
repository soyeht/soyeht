//! The switch that keeps the computer awake for the agents (contract 27): what the person's
//! presses ask of the engine. The rules are `soyeht_client::keep_awake`; this sends the request.

use super::Workbench;
use gpui::Context;
use soyeht_client::Command;

impl Workbench {
    /// The switch of the popover or of Preferences: asks the engine to take or let go of the lock.
    /// The switch shows the new position, pending, until the engine answers.
    pub(crate) fn set_keep_awake(&mut self, on: bool, cx: &mut Context<Self>) {
        if let Some(command) = self.state.keep_awake.ask(on) {
            self.send_telling(Command::KeepAwake(command));
            cx.notify();
        }
    }

    /// A choice of the battery floor: the charge at which a battery stops being drained.
    pub(crate) fn choose_battery_floor(&mut self, percent: i64, cx: &mut Context<Self>) {
        if let Some(command) = self.state.keep_awake.choose_floor(percent) {
            self.send_telling(Command::KeepAwake(command));
            cx.notify();
        }
    }
}
