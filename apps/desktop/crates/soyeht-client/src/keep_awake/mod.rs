//! Keeping the computer awake for the agents (contract 27, ADR 0193): what the window knows of
//! the engine's wake lock, what the switch and its popover say about it, and the requests that
//! change it.
//!
//! The engine holds the lock and owns the state. The window keeps the last [`PowerStatus`] the
//! engine sent and the battery floor, asks for a change with `settings.set` and shows the switch
//! as pending until the engine answers, which can take a moment: the system has to take, or let
//! go of, the lock first. Every sentence is a text of `x-clientPolicy`; every number the person
//! can pick is a choice of the setting.

mod commands;
#[cfg(test)]
mod tests;
mod view;

pub use commands::{Command, run};
pub use view::{Line, Look, View, floor_label};

use serde_json::Value;
use soyeht_protocol::{PowerStatus, setting};

/// The sentences of the switch, its popover and its panel of Preferences, from `x-clientPolicy`,
/// which the Mac reads too.
pub mod text {
    pub use soyeht_protocol::client_policy::{
        KEEP_AWAKE_BATTERY_FLOOR_ONLY as BATTERY_FLOOR_ONLY,
        KEEP_AWAKE_BATTERY_FLOOR_TITLE as BATTERY_FLOOR_TITLE,
        KEEP_AWAKE_BATTERY_NOTE as BATTERY_NOTE, KEEP_AWAKE_FAILED as FAILED,
        KEEP_AWAKE_HELP as HELP, KEEP_AWAKE_LID_NOTE as LID_NOTE,
        KEEP_AWAKE_PAUSED_BATTERY_ONLY as PAUSED_BATTERY_ONLY,
        KEEP_AWAKE_PAUSED_FLOOR as PAUSED_FLOOR, KEEP_AWAKE_TITLE as TITLE,
        KEEP_AWAKE_UNSUPPORTED as UNSUPPORTED,
    };
}

/// The floors a person may pick, in the order they are listed: the choices of the setting.
pub fn floors() -> &'static [i64] {
    setting::POWER_BATTERY_FLOOR_PERCENT_CHOICES
}

/// The floor that means "never on battery" (contract 27, section 2).
pub const NEVER_ON_BATTERY: i64 = 100;

/// What the engine says about the lock, and what the person asked of it that it has not yet
/// answered.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct KeepAwake {
    /// The engine's last word; none until the first answer, or from an engine that does not know
    /// the method.
    status: Option<PowerStatus>,
    /// The `power.batteryFloorPercent` the engine holds.
    floor: Option<i64>,
    /// The position of the switch the person asked for, until the engine answers.
    pending: Option<bool>,
}

/// What the replica learns from the engine about the lock.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// The state and the floor, read when the window connected.
    Loaded { status: PowerStatus, floor: i64 },
    /// The engine took the switch's change: the state that follows is the one it sends as
    /// `power.changed`.
    Answered,
    /// The engine took a new floor.
    FloorSet(i64),
    /// The engine did not take a change, or the connection ended before it answered.
    Refused,
}

impl KeepAwake {
    pub fn apply(&mut self, event: Event) {
        match event {
            Event::Loaded { status, floor } => {
                self.status = Some(status);
                self.floor = Some(floor);
            }
            Event::Answered | Event::Refused => self.pending = None,
            Event::FloorSet(percent) => self.floor = Some(percent),
        }
    }

    /// `power.changed`: the engine let go of the lock, took it, or paused it. A state that arrives
    /// is also an answer to a switch that waited for it.
    pub fn changed(&mut self, status: PowerStatus) {
        if self.pending == Some(status.keep_awake) {
            self.pending = None;
        }
        self.status = Some(status);
    }

    /// `settings.changed` for one of the two settings; false for any other key.
    pub fn setting_changed(&mut self, key: &str, value: &Value) -> bool {
        match key {
            setting::POWER_BATTERY_FLOOR_PERCENT => {
                self.floor = value.as_i64().or(self.floor);
                true
            }
            setting::POWER_KEEP_AWAKE => true,
            _ => false,
        }
    }

    /// The person moved the switch: it shows the new position, pending, until the engine answers.
    /// Returns the command to send, or none while the switch cannot be moved.
    pub fn ask(&mut self, on: bool) -> Option<Command> {
        if !self.view().can_change {
            return None;
        }
        self.pending = Some(on);
        Some(Command::SetKeepAwake(on))
    }

    /// The person chose a floor. Returns the command to send, or none for a value that is not one
    /// of the setting's choices or the floor it already is. The choice is shown once the engine
    /// has taken it.
    pub fn choose_floor(&self, percent: i64) -> Option<Command> {
        (floors().contains(&percent) && self.floor != Some(percent))
            .then_some(Command::SetBatteryFloor(percent))
    }

    /// What the switch, its popover and Preferences show.
    pub fn view(&self) -> View {
        View::of(self.status.as_ref(), self.floor, self.pending)
    }
}
