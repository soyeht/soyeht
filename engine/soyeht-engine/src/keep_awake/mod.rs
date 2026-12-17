//! Keeping the computer awake while agents work (ADR 0193, contract 27).
//!
//! The person's request is the setting `power.keepAwake`; the floor under which a battery is not
//! drained is `power.batteryFloorPercent`. The engine, which outlives the window and runs the
//! agents, holds the system's lock and tells every client what it did (`power.status`, and
//! `power.changed` when it changes).
//!
//! The lock is the system's own call and can block, so nothing here makes it under the Core lock
//! (ADR 0079):
//!
//! - turning the setting on or off answers through `Outcome::Offload`: the lock is made off the
//!   lock, and the setting is stored, the state recorded and the event sent under it;
//! - [`watch`] runs beside the tick. It looks at the power source every minute, holds again
//!   when mains power returns, lets go when the charge reaches the floor, and tries again a lock
//!   the system refused. It is also what holds the lock at the start of an engine whose setting
//!   was left on.

mod policy;
mod port;

use crate::{
    core::Core,
    core_lock::{self, Shared},
    dispatch::Outcome,
    errors::{self, Result},
    model,
    offload::{Offload, SharedPort},
    settings,
    streak::Streak,
};
use policy::Want;
use serde_json::{Value, json};
use soyeht_platform::{
    log::{self, Failure as _},
    power::{self, Lid, Source, helper},
};
use soyeht_protocol::{
    PowerState, PowerStatus, event,
    profile::{self, Profile},
    setting,
};
use std::{
    path::{Path, PathBuf},
    time::Duration,
};

pub(crate) use port::SystemAwake;
pub use port::{Applied, AwakePort, Helper};

/// How often the power source is read again.
const POLL: Duration = Duration::from_secs(60);
/// How long the system may take to hold or let go before the request that asked is answered with
/// an error.
const SYSTEM_WAIT: Duration = Duration::from_secs(30);

/// What the Core holds of the wake lock: the port to the system, and what was last done.
pub(crate) struct State {
    port: SharedPort<dyn AwakePort>,
    status: PowerStatus,
    /// Where the Mac's power helper of this engine's profile listens.
    helper_socket: PathBuf,
}

impl State {
    pub(crate) fn new(port: Box<dyn AwakePort>) -> Self {
        Self {
            port: SharedPort::new(port),
            helper_socket: helper_socket(&profile::DEV),
            status: PowerStatus {
                keep_awake: false,
                state: PowerState::Off,
                paused_reason: None,
                lid_covered: false,
                battery_percent: None,
            },
        }
    }
}

/// The socket of the power helper that goes with `profile`'s app.
fn helper_socket(profile: &Profile) -> PathBuf {
    helper::socket_path(profile.powerd_launchd_label)
}

impl State {
    /// Looks for the power helper of `profile`, the one the app of that profile registers.
    pub(crate) fn use_helper_of(&mut self, profile: &Profile) {
        self.helper_socket = helper_socket(profile);
    }
}

impl std::fmt::Debug for State {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_tuple("State").field(&self.status).finish()
    }
}

impl State {
    /// Whether nothing is asked and nothing is held.
    fn is_idle(&self) -> bool {
        !self.status.keep_awake && self.status.state == PowerState::Off
    }
}

/// What a pass off the lock found and did.
struct Pass {
    wish: bool,
    want: Want,
    source: Source,
    applied: std::result::Result<Applied, power::Error>,
}

/// Looks at the power source, decides, and asks the system. It runs off the Core lock.
fn pass(port: &SharedPort<dyn AwakePort>, wish: bool, floor: i64, socket: &Path) -> Result<Pass> {
    port.with(|port| {
        let source = port.source();
        let want = policy::decide(wish, floor, source);
        let helper = Helper {
            socket,
            floor_percent: u8::try_from(floor).unwrap_or(100),
        };
        let applied = port.apply(want == Want::Hold, helper);
        Ok(Pass {
            wish,
            want,
            source,
            applied,
        })
    })
}

/// What a pass leaves as the state, in the protocol's words.
fn status_after(pass: &Pass) -> PowerStatus {
    let (state, paused_reason, lid_covered) = match (&pass.applied, pass.want.clone()) {
        (Ok(applied), Want::Hold) if applied.held => match applied.lid {
            Lid::Covered => (PowerState::Held, None, true),
            Lid::Uncovered => (PowerState::Held, None, false),
            Lid::NeedsApproval => (PowerState::NeedsApproval, None, false),
        },
        (Ok(_), Want::Pause(reason)) => (PowerState::Paused, Some(reason), false),
        (Ok(_), _) => (PowerState::Off, None, false),
        (Err(power::Error::Unsupported), _) => (PowerState::Unsupported, None, false),
        (Err(_), _) => (PowerState::Failed, None, false),
    };
    PowerStatus {
        keep_awake: pass.wish,
        state,
        paused_reason,
        lid_covered,
        battery_percent: pass
            .source
            .percent
            .filter(|_| pass.source.on_battery)
            .map(u32::from),
    }
}

/// Records what a pass did, and tells the clients when it changed what they show.
fn record(core: &mut Core, pass: &Pass) -> Result<()> {
    let status = status_after(pass);
    if let Err(error) = &pass.applied {
        log::failure("engine.keep_awake_failed", error);
    }
    if core.host.power.status == status {
        return Ok(());
    }
    core.host.power.status = status;
    core.transient_event(
        event::POWER_CHANGED,
        model::to_value(&core.host.power.status)?,
    )
}

fn floor(core: &Core) -> Result<i64> {
    settings::read(&core.store, setting::POWER_BATTERY_FLOOR_PERCENT)?
        .as_i64()
        .ok_or_else(|| errors::internal("The battery floor is not a number"))
}

/// `power.status`.
pub(crate) fn status(core: &Core) -> Result<Value> {
    model::to_value(&core.host.power.status)
}

/// `settings.set power.keepAwake`: the lock is made or let go off the Core lock, then the setting
/// is stored under it.
pub(crate) fn set(
    core: &mut Core,
    connection: &str,
    params: &Value,
    wish: bool,
) -> Result<Outcome> {
    let port = core.host.power.port.clone();
    let socket = core.host.power.helper_socket.clone();
    let floor = floor(core)?;
    let connection = connection.to_owned();
    let params = params.clone();
    Ok(Outcome::Offload(Offload::new(
        "The system took too long to change the wake lock",
        SYSTEM_WAIT,
        move || pass(&port, wish, floor, &socket),
        move |core, pass| {
            let pass = pass?;
            let result = core.store_setting(
                &connection,
                &params,
                setting::POWER_KEEP_AWAKE,
                &json!(wish),
            )?;
            record(core, &pass)?;
            Ok(Outcome::Reply(result))
        },
    )))
}

/// What the next pass of the watch is made with.
struct Planned {
    port: SharedPort<dyn AwakePort>,
    wish: bool,
    floor: i64,
    socket: PathBuf,
}

/// The pass the watch makes next, or none when the lock is not asked for and nothing is held.
fn plan(core: &Core) -> Result<Option<Planned>> {
    let wish = settings::read(&core.store, setting::POWER_KEEP_AWAKE)?
        .as_bool()
        .unwrap_or(false);
    if !wish && core.host.power.is_idle() {
        return Ok(None);
    }
    Ok(Some(Planned {
        port: core.host.power.port.clone(),
        wish,
        floor: floor(core)?,
        socket: core.host.power.helper_socket.clone(),
    }))
}

/// Keeps the lock in step with the setting and the power source for as long as the engine runs.
pub(crate) async fn watch(core: Shared) -> Result<()> {
    let mut failures = Streak::once();
    loop {
        let planned = core_lock::with(&core, "keep_awake", |core| plan(core)).await?;
        if let Some(planned) = planned {
            let found = tokio::task::spawn_blocking(move || {
                pass(&planned.port, planned.wish, planned.floor, &planned.socket)
            })
            .await;
            let recorded = core_lock::with(&core, "keep_awake", move |core| {
                Ok(match found {
                    Ok(Ok(found)) => record(core, &found).map_err(|error| error.failure_kind()),
                    Ok(Err(error)) => Err(error.failure_kind()),
                    Err(error) => Err(if error.is_panic() {
                        "pass_panicked"
                    } else {
                        "pass_cancelled"
                    }
                    .to_owned()),
                })
            })
            .await?;
            match recorded {
                Ok(()) => {
                    failures.succeed();
                }
                Err(kind) => {
                    if failures.fail(&kind) {
                        log::event("engine.keep_awake_error", &[("kind", &kind)]);
                    }
                }
            }
        }
        tokio::time::sleep(POLL).await;
    }
}

#[cfg(test)]
mod tests;
