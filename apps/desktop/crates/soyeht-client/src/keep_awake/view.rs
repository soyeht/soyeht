//! What the switch, its popover and Preferences show, decided from the engine's state alone so
//! that every rule is a unit test and the two views never disagree.

use super::{NEVER_ON_BATTERY, text};
use soyeht_protocol::{PowerPauseReason, PowerState, PowerStatus};

/// How the switch looks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Look {
    /// Not asked, or the system said no: the switch reads off.
    Off,
    /// Held: the switch reads on.
    On,
    /// Asked, and let go for a reason that ends by itself: the switch reads on in the warning
    /// colour and the line says why.
    Paused,
}

/// A sentence under the switch, and whether it is a problem.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    pub text: String,
    pub problem: bool,
}

/// Everything the views read.
#[derive(Debug, Clone, PartialEq)]
pub struct View {
    pub look: Look,
    /// Where the knob is: the position the person asked for while the engine has not answered.
    pub on: bool,
    /// A change waits for the engine's answer.
    pub busy: bool,
    /// The engine has told its state: until it has, the switch is out of reach.
    pub loaded: bool,
    /// The switch can be pressed: the engine has answered, can hold a lock here, and is not
    /// answering a change.
    pub can_change: bool,
    /// Why the lock is let go, or that it failed or cannot be held.
    pub line: Option<Line>,
    /// Said while the lock is held and the lid is not covered.
    pub lid_note: Option<&'static str>,
    /// Said while the lock is held with the lid covered on a computer that runs on its battery.
    pub battery_note: Option<&'static str>,
    /// The floor the engine holds; the default until the engine has said.
    pub floor: i64,
}

/// The default of `power.batteryFloorPercent`, until the engine has said.
fn default_floor() -> i64 {
    soyeht_protocol::setting::default_value(soyeht_protocol::setting::POWER_BATTERY_FLOOR_PERCENT)
        .map_or(0, |value| value.as_i64().unwrap_or_default())
}

fn problem(sentence: &str) -> Line {
    Line {
        text: sentence.to_owned(),
        problem: true,
    }
}

/// "Paused: battery at {percent}%." with the charge the engine read, or the floor when it read
/// none.
fn paused_at_floor(status: &PowerStatus, floor: i64) -> String {
    let percent = status
        .battery_percent
        .map_or_else(|| floor.to_string(), |charge| charge.to_string());
    text::PAUSED_FLOOR.replace("{percent}", &percent)
}

impl View {
    pub(super) fn of(
        status: Option<&PowerStatus>,
        floor: Option<i64>,
        pending: Option<bool>,
    ) -> Self {
        let floor = floor.unwrap_or_else(default_floor);
        let Some(status) = status else {
            return Self {
                look: Look::Off,
                loaded: false,
                on: pending.unwrap_or(false),
                busy: pending.is_some(),
                can_change: false,
                line: None,
                lid_note: None,
                battery_note: None,
                floor,
            };
        };
        let (look, line) = match status.state {
            PowerState::Held => (Look::On, None),
            PowerState::Paused => {
                let sentence = match status.paused_reason {
                    Some(PowerPauseReason::BatteryOnly) => text::PAUSED_BATTERY_ONLY.to_owned(),
                    _ => paused_at_floor(status, floor),
                };
                (
                    Look::Paused,
                    Some(Line {
                        text: sentence,
                        problem: true,
                    }),
                )
            }
            PowerState::Unsupported => (Look::Off, Some(problem(text::UNSUPPORTED))),
            PowerState::Failed => (Look::Off, Some(problem(text::FAILED))),
            _ => (Look::Off, None),
        };
        let held = status.state == PowerState::Held;
        Self {
            look,
            loaded: true,
            on: pending.unwrap_or(matches!(look, Look::On | Look::Paused)),
            busy: pending.is_some(),
            can_change: pending.is_none() && status.state != PowerState::Unsupported,
            line,
            lid_note: (held && !status.lid_covered).then_some(text::LID_NOTE),
            battery_note: (held && status.lid_covered && status.battery_percent.is_some())
                .then_some(text::BATTERY_NOTE),
            floor,
        }
    }
}

/// The words of one choice of the floor: the charge, or "Never on battery".
pub fn floor_label(percent: i64) -> String {
    if percent == NEVER_ON_BATTERY {
        text::BATTERY_FLOOR_ONLY.to_owned()
    } else {
        format!("{percent}%")
    }
}
