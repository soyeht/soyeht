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
//!
//! The setting is the truth and the system's lock follows it. Every pass, whoever makes it, takes
//! a number under the Core lock (`State::issue`), and a pass that is no longer the newest does not
//! touch the lock when its turn on the port comes, and is not recorded. So two requests that
//! finish in the other order, a request that was answered late, and a watch pass that a switch
//! overtook leave the lock as the newest pass wanted it. When a pass was lost this way, or a
//! request failed, the watch is woken to make a pass of its own at once, and it makes one
//! whatever the setting says, so a lock that no state accounts for is let go within a minute at
//! most.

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
    power::{self, Source},
};
use soyeht_protocol::{PowerState, PowerStatus, event, setting};
use std::{
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};
use tokio::sync::Notify;

pub(crate) use port::SystemAwake;
pub use port::{Applied, AwakePort};

/// How often the power source is read again.
const POLL: Duration = Duration::from_secs(60);
/// How long the system may take to hold or let go before the request that asked is answered with
/// an error.
const SYSTEM_WAIT: Duration = Duration::from_secs(30);

/// What the Core holds of the wake lock: the port to the system, and what was last done.
pub(crate) struct State {
    port: SharedPort<dyn AwakePort>,
    status: PowerStatus,
    /// The number of the newest pass; a pass with another number has been overtaken.
    newest: Arc<AtomicU64>,
    /// Wakes the watch before its minute is over.
    wake: Arc<Notify>,
}

impl State {
    pub(crate) fn new(port: Box<dyn AwakePort>) -> Self {
        Self {
            port: SharedPort::new(port),
            newest: Arc::new(AtomicU64::new(0)),
            wake: Arc::new(Notify::new()),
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

impl std::fmt::Debug for State {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_tuple("State").field(&self.status).finish()
    }
}

impl State {
    /// The number of a new pass, which overtakes every one before it. Under the Core lock.
    fn issue(&self) -> u64 {
        self.newest.fetch_add(1, Ordering::SeqCst) + 1
    }

    fn is_newest(&self, number: u64) -> bool {
        self.newest.load(Ordering::SeqCst) == number
    }

    /// Overtakes the passes in flight and has the watch look at the lock again now.
    fn reconcile_soon(&self) {
        self.issue();
        self.wake.notify_one();
    }
}

/// What the port needs to know to take its turn.
#[derive(Clone)]
struct Turn {
    port: SharedPort<dyn AwakePort>,
    newest: Arc<AtomicU64>,
    number: u64,
}

impl Turn {
    /// A new pass's turn, from the state under the Core lock.
    fn issue(state: &State) -> Self {
        Self {
            port: state.port.clone(),
            newest: Arc::clone(&state.newest),
            number: state.issue(),
        }
    }
}

/// What a pass off the lock found and did.
struct Pass {
    number: u64,
    wish: bool,
    want: Want,
    source: Source,
    applied: std::result::Result<Applied, power::Error>,
}

/// Looks at the power source, decides, and asks the system, when no newer pass has been issued by
/// the time this one has the port. It runs off the Core lock. Nothing asks for the power source
/// when the lock is not wanted, which is what keeps this cheap to make every minute.
fn pass(turn: &Turn, wish: bool, floor: i64) -> Result<Option<Pass>> {
    turn.port.with(|port| {
        if turn.newest.load(Ordering::SeqCst) != turn.number {
            return Ok(None);
        }
        let source = if wish { port.source() } else { Source::MAINS };
        let want = policy::decide(wish, floor, source);
        let applied = port.apply(want == Want::Hold);
        Ok(Some(Pass {
            number: turn.number,
            wish,
            want,
            source,
            applied,
        }))
    })
}

/// What a pass leaves as the state, in the protocol's words.
fn status_after(pass: &Pass) -> PowerStatus {
    let (state, paused_reason, lid_covered) = match (&pass.applied, pass.want.clone()) {
        (Ok(applied), Want::Hold) if applied.held => (PowerState::Held, None, applied.lid_covered),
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

/// What recording a pass came to.
#[derive(Debug, PartialEq, Eq)]
enum Recorded {
    /// A newer pass or a newer setting overtook it: nothing was changed.
    Dropped,
    Done,
    /// The system refused; the kind of the failure.
    Failed(String),
}

/// Records what a pass did, and tells the clients when it changed what they show. A pass that was
/// overtaken is dropped. A failure is returned, not logged: whoever called knows whether it can
/// repeat.
fn record(core: &mut Core, pass: &Pass) -> Result<Recorded> {
    if !core.host.power.is_newest(pass.number) || pass.wish != wish(core)? {
        return Ok(Recorded::Dropped);
    }
    let status = status_after(pass);
    let failure = pass
        .applied
        .as_ref()
        .err()
        .map(|error| error.failure_kind());
    if core.host.power.status != status {
        core.host.power.status = status;
        core.transient_event(
            event::POWER_CHANGED,
            model::to_value(&core.host.power.status)?,
        )?;
    }
    Ok(failure.map_or(Recorded::Done, Recorded::Failed))
}

/// What the person asked for.
fn wish(core: &Core) -> Result<bool> {
    Ok(settings::read(&core.store, setting::POWER_KEEP_AWAKE)?
        .as_bool()
        .unwrap_or(false))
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
///
/// A request that was overtaken, by a later one or by its own lateness, stores nothing and answers
/// with the setting as it is: the newest request stores its own wish. Every way a request does not
/// get to record what it did wakes the watch, which then brings the lock to the setting.
pub(crate) fn set(
    core: &mut Core,
    connection: &str,
    params: &Value,
    wish: bool,
) -> Result<Outcome> {
    let turn = Turn::issue(&core.host.power);
    let floor = floor(core)?;
    let connection = connection.to_owned();
    let params = params.clone();
    Ok(Outcome::Offload(Offload::new(
        "The system took too long to change the wake lock",
        SYSTEM_WAIT,
        move || pass(&turn, wish, floor),
        move |core, found| {
            let pass = match found {
                Ok(Some(pass)) if core.host.power.is_newest(pass.number) => pass,
                Ok(_) => {
                    core.host.power.reconcile_soon();
                    return Ok(Outcome::Reply(json!({
                        "key": setting::POWER_KEEP_AWAKE,
                        "value": self::wish(core)?,
                    })));
                }
                Err(error) => {
                    core.host.power.reconcile_soon();
                    return Err(error);
                }
            };
            let result = core.store_setting(
                &connection,
                &params,
                setting::POWER_KEEP_AWAKE,
                &json!(wish),
            )?;
            if let Recorded::Failed(kind) = record(core, &pass)? {
                log::event("engine.keep_awake_failed", &[("kind", &kind)]);
            }
            Ok(Outcome::Reply(result))
        },
    )))
}

/// The pass the watch makes next, from the state under the Core lock.
fn plan(core: &Core) -> Result<(Turn, bool, i64, Arc<Notify>)> {
    Ok((
        Turn::issue(&core.host.power),
        wish(core)?,
        floor(core)?,
        Arc::clone(&core.host.power.wake),
    ))
}

/// One pass of the watch: looks, decides, asks the system off the Core lock, and records. Returns
/// what to wait on before the next, and the kind of a failure that is to be logged.
async fn reconcile(core: &Shared, failures: &mut Streak) -> Result<(Arc<Notify>, Option<String>)> {
    let (turn, wish, floor, wake) = core_lock::with(core, "keep_awake", |core| plan(core)).await?;
    let found = tokio::task::spawn_blocking(move || pass(&turn, wish, floor)).await;
    let recorded = core_lock::with(core, "keep_awake", move |core| {
        Ok(match found {
            Ok(Ok(Some(found))) => record(core, &found).map_err(|error| error.failure_kind()),
            Ok(Ok(None)) => Ok(Recorded::Dropped),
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
    let to_log = match recorded {
        Ok(Recorded::Dropped) => None,
        Ok(Recorded::Done) => {
            failures.succeed();
            None
        }
        Ok(Recorded::Failed(kind)) | Err(kind) => failures.fail(&kind).then_some(kind),
    };
    Ok((wake, to_log))
}

/// Keeps the lock in step with the setting and the power source for as long as the engine runs. A
/// failure that repeats is logged at its first pass and when its kind changes (`Streak`).
pub(crate) async fn watch(core: Shared) -> Result<()> {
    let mut failures = Streak::once();
    loop {
        let (wake, to_log) = reconcile(&core, &mut failures).await?;
        if let Some(kind) = to_log {
            log::event("engine.keep_awake_failed", &[("kind", &kind)]);
        }
        tokio::select! {
            () = tokio::time::sleep(POLL) => {}
            () = wake.notified() => {}
        }
    }
}

/// Lets go of the lock when the engine ends. The state is dropped with the last `Arc` of the Core,
/// which is later than the end of the engine's tasks and not a thing to rely on for a lock that
/// changed the system (the lid action of Windows is put back by the drop of the hold). The pass
/// that does it overtakes any in flight, so none holds the lock again after it.
pub(crate) async fn release(core: &Shared) {
    let issued =
        core_lock::with(core, "keep_awake", |core| Ok(Turn::issue(&core.host.power))).await;
    let released = match issued {
        Ok(turn) => {
            tokio::task::spawn_blocking(move || turn.port.with(|port| Ok(port.apply(false)))).await
        }
        Err(error) => return log::failure("engine.keep_awake_release_failed", &error),
    };
    match released {
        Ok(Ok(Ok(_))) => {}
        Ok(Ok(Err(error))) => log::failure("engine.keep_awake_release_failed", &error),
        Ok(Err(error)) => log::failure("engine.keep_awake_release_failed", &error),
        Err(error) => log::event(
            "engine.keep_awake_release_failed",
            &[(
                "kind",
                if error.is_panic() {
                    "pass_panicked"
                } else {
                    "pass_cancelled"
                },
            )],
        ),
    }
}

#[cfg(test)]
mod tests;
