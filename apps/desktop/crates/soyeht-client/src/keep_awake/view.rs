//! What the switch, its popover and Preferences show, decided from the engine's state alone so
//! that every rule is a unit test and the two views never disagree.

use super::{NEVER_ON_BATTERY, text};
use soyeht_protocol::{PowerPauseReason, PowerState, PowerStatus};

/// How the switch looks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Look {
    /// Not asked, or paused because no agent is working: the switch reads quiet.
    Off,
    /// Held: the switch reads on.
    On,
    /// Asked, and not held: paused for a reason that ends by itself, refused by the system, a
    /// system that cannot hold a lock, or a state this build does not know. The switch reads on in
    /// the warning color, since it is still asked for, and a press turns the wish off.
    Waiting,
}

/// Everything the views read.
#[derive(Debug, Clone, PartialEq)]
pub struct View {
    pub look: Look,
    /// Where the knob is: the position the person asked for while the engine has not answered,
    /// else the wish the engine holds.
    pub on: bool,
    /// A change waits for the engine's answer.
    pub busy: bool,
    /// The engine has told its state: until it has, the switch is out of reach.
    pub loaded: bool,
    /// The switch can be pressed: the engine has answered and is not answering a change. A system
    /// that cannot hold a lock still lets a wish that is on be turned off.
    pub can_change: bool,
    /// The battery floor can be chosen: the engine has answered and the system can hold a lock.
    pub can_choose_floor: bool,
    /// Why the lock is let go, or that it failed or cannot be held.
    pub line: Option<String>,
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
                can_choose_floor: false,
                line: None,
                lid_note: None,
                battery_note: None,
                floor,
            };
        };
        let held = status.state == PowerState::Held;
        let idle = status.state == PowerState::Paused
            && status.paused_reason == Some(PowerPauseReason::NoAgentWorking);
        let line = match status.state {
            PowerState::Paused => match status.paused_reason {
                Some(PowerPauseReason::BatteryOnly) => Some(text::PAUSED_BATTERY_ONLY.to_owned()),
                Some(PowerPauseReason::BatteryFloor) => Some(paused_at_floor(status, floor)),
                Some(PowerPauseReason::NoAgentWorking) => {
                    Some(soyeht_protocol::client_policy::KEEP_AWAKE_AGENT_IDLE.to_owned())
                }
                _ => None,
            },
            PowerState::NeedsApproval => {
                Some(soyeht_protocol::client_policy::KEEP_AWAKE_NEEDS_APPROVAL.to_owned())
            }
            PowerState::Unsupported => Some(text::UNSUPPORTED.to_owned()),
            PowerState::Failed => Some(text::FAILED.to_owned()),
            _ => None,
        };
        let look = match (status.keep_awake, held, idle) {
            (_, true, _) => Look::On,
            (true, false, false) => Look::Waiting,
            _ => Look::Off,
        };
        // Nothing is held by a system that cannot, so a wish that is off cannot be turned on there.
        let cannot = status.state == PowerState::Unsupported && !status.keep_awake;
        Self {
            look,
            loaded: true,
            on: pending.unwrap_or(status.keep_awake || held),
            busy: pending.is_some(),
            can_change: pending.is_none() && !cannot,
            can_choose_floor: status.state != PowerState::Unsupported,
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
