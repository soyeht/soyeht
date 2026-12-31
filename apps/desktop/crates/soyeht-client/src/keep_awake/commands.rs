//! What the switch and the floor ask of the engine: the request, and how its answer, or its
//! failure, comes back to the replica.

use super::{Event, floors};
use crate::{Error, Result, commands::key, event::Event as ClientEvent, rpc::Rpc};
use serde_json::Value;
use soyeht_protocol::{
    PowerStatus, PowerStatusParams, Request, SettingsGetParams, SettingsGetResult,
    SettingsSetParams, setting,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// Read the engine's state and the floor.
    Load,
    /// Turn the switch on or off.
    SetKeepAwake(bool, u64),
    /// Choose the charge at which a battery stops being drained: one of the setting's choices.
    SetBatteryFloor(i64, u64),
}

impl Command {
    /// What the replica learns when this command fails: a change that was not taken stops waiting
    /// for its answer. A read that fails leaves the switch as it was.
    pub fn failure(&self) -> Option<Event> {
        match self {
            Self::Load | Self::SetBatteryFloor(..) => None,
            Self::SetKeepAwake(_, id) => Some(Event::Refused(*id)),
        }
    }

    /// An engine that does not know the method fails the read, and the switch stays unavailable:
    /// there is nothing for the person to be told.
    pub fn failure_is_shown_in_place(&self) -> bool {
        matches!(self, Self::Load)
    }
}

fn set(key_name: &str, value: Value) -> Request {
    Request::SettingsSet(SettingsSetParams {
        key: key_name.to_owned(),
        value,
        idempotency_key: key(),
    })
}

/// The request a change is, when it is one.
pub(super) fn change(command: &Command) -> Result<Request> {
    match command {
        Command::SetKeepAwake(on, _) => Ok(set(setting::POWER_KEEP_AWAKE, Value::Bool(*on))),
        Command::SetBatteryFloor(percent, _) if floors().contains(percent) => Ok(set(
            setting::POWER_BATTERY_FLOOR_PERCENT,
            Value::from(*percent),
        )),
        Command::SetBatteryFloor(..) => Err(Error::Invalid("not a choice of the battery floor")),
        Command::Load => Err(Error::Invalid("a read is not a change")),
    }
}

/// The request that reads the engine's state.
pub(super) fn status_request() -> Request {
    Request::PowerStatus(PowerStatusParams {})
}

/// Carries `command` out on the connection that is up.
pub fn run(rpc: &Rpc, command: &Command) -> Result<Option<ClientEvent>> {
    let event = match command {
        Command::Load => {
            let status: PowerStatus = serde_json::from_value(rpc.call(&status_request())?)?;
            let held: SettingsGetResult =
                serde_json::from_value(rpc.call(&Request::SettingsGet(SettingsGetParams {
                    key: setting::POWER_BATTERY_FLOOR_PERCENT.to_owned(),
                }))?)?;
            let floor = held
                .value
                .as_i64()
                .ok_or(Error::Invalid("the battery floor is not a number"))?;
            Event::Loaded { status, floor }
        }
        Command::SetKeepAwake(_, id) => {
            rpc.call(&change(command)?)?;
            Event::Answered(*id)
        }
        Command::SetBatteryFloor(percent, version) => {
            rpc.call(&change(command)?)?;
            Event::FloorSet(*percent, *version)
        }
    };
    Ok(Some(ClientEvent::KeepAwake(event)))
}
