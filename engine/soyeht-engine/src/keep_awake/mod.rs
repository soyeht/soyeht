//! Keeping the computer awake while agents work (ADR 0193, contract 27).
//!
//! The person's request is the setting `power.keepAwake`, narrowed to the time an agent works by
//! `power.keepAwakeOnlyWhileAgentsWork` (`work`); the floor under which a battery is not drained is
//! `power.batteryFloorPercent`. The engine, which outlives the window and runs the agents, holds
//! the system's lock and tells every client what it did (`power.status`, and `power.changed` when
//! it changes).
//!
//! The lock is the system's own call and can block, so nothing here makes it under the Core lock
//! (ADR 0079):
//!
//! - turning the setting on or off stores it under the lock when the request arrives, and answers
//!   through `Outcome::Offload`: the lock is made off the lock, and the state is recorded and the
//!   event sent under it;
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
mod work;

pub(crate) use work::{note_output, note_work, observe};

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
use policy::{Agents, Want, Wish};
use serde_json::{Value, json};
use soyeht_platform::{
    log::{self, Failure as _},
    power::{self, Lid, Source, helper},
};
use soyeht_protocol::{
    PowerState, PowerStatus, event, limits,
    profile::{self, Profile},
    setting,
};
use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::Duration,
};
use tokio::sync::Notify;

pub(crate) use port::SystemAwake;
pub use port::{Applied, AwakePort, Helper};

/// How often the power source is read again.
const POLL: Duration = Duration::from_secs(60);
/// How long the system may take to hold or let go before the request that asked is answered with
/// an error.
const SYSTEM_WAIT: Duration = Duration::from_secs(limits::POWER_LOCK_WAIT_SEC as u64);
/// How long the engine waits for the lock to be let go when it ends.
const RELEASE_WAIT: Duration = Duration::from_secs(5);

/// What the Core holds of the wake lock: the port to the system, and what was last done.
pub(crate) struct State {
    port: SharedPort<dyn AwakePort>,
    status: PowerStatus,
    /// What is known of the agents' work.
    work: work::Work,
    /// The number of the newest pass; a pass with another number has been overtaken.
    newest: Arc<AtomicU64>,
    /// Set when the engine ends: no pass holds the lock after it.
    closed: Arc<AtomicBool>,
    /// Wakes the watch before its minute is over.
    wake: Arc<Notify>,
    /// Where the Mac's power helper of this engine's profile listens.
    helper_socket: PathBuf,
}

impl State {
    pub(crate) fn new(port: Box<dyn AwakePort>, grace: Option<Duration>) -> Self {
        Self {
            port: SharedPort::new(port),
            work: work::Work::new(grace),
            newest: Arc::new(AtomicU64::new(0)),
            closed: Arc::new(AtomicBool::new(false)),
            wake: Arc::new(Notify::new()),
            helper_socket: helper_socket(&profile::DEV),
            status: PowerStatus {
                keep_awake: false,
                state: PowerState::Off,
                paused_reason: None,
                release_at: None,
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
    closed: Arc<AtomicBool>,
    number: u64,
    socket: PathBuf,
}

impl Turn {
    /// A new pass's turn, from the state under the Core lock.
    fn issue(state: &State) -> Self {
        Self {
            port: state.port.clone(),
            newest: Arc::clone(&state.newest),
            closed: Arc::clone(&state.closed),
            number: state.issue(),
            socket: state.helper_socket.clone(),
        }
    }
}

/// What a pass off the lock found and did.
struct Pass {
    number: u64,
    wish: Wish,
    want: Want,
    source: Source,
    applied: std::result::Result<Applied, power::Error>,
}

/// Looks at the power source, decides, and asks the system, when no newer pass has been issued by
/// the time this one has the port. It runs off the Core lock. Nothing asks for the power source
/// when the lock is not wanted, which is what keeps this cheap to make every minute.
fn pass(turn: &Turn, wish: Wish, floor: i64) -> Result<Option<Pass>> {
    turn.port.with(|port| {
        if turn.closed.load(Ordering::SeqCst) || turn.newest.load(Ordering::SeqCst) != turn.number {
            return Ok(None);
        }
        let source = if wish.keep_awake {
            port.source()
        } else {
            Source::MAINS
        };
        let want = policy::decide(wish, floor, source);
        let helper = Helper {
            socket: &turn.socket,
            floor_percent: u8::try_from(floor).unwrap_or(100),
        };
        let applied = port.apply(want == Want::Hold, helper);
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
    // Held with no agent at work: the clients are told when it is let go.
    let release_at = match pass.wish.agents {
        Agents::Lingering { until_ms }
            if pass.wish.only_while_working
                && matches!(state, PowerState::Held | PowerState::NeedsApproval) =>
        {
            Some(model::timestamp_of(until_ms))
        }
        _ => None,
    };
    PowerStatus {
        keep_awake: pass.wish.keep_awake,
        state,
        paused_reason,
        release_at,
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
    if !core.host.power.is_newest(pass.number)
        || pass.wish.keep_awake != setting_is_on(core, setting::POWER_KEEP_AWAKE)?
        || pass.wish.only_while_working != only_while_working(core)?
    {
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

fn setting_is_on(core: &Core, key: &str) -> Result<bool> {
    Ok(settings::read(&core.store, key)?.as_bool().unwrap_or(false))
}

fn only_while_working(core: &Core) -> Result<bool> {
    setting_is_on(core, setting::POWER_KEEP_AWAKE_ONLY_WHILE_AGENTS_WORK)
}

/// What is asked of the lock now: what the person asked for, and whether an agent is at work. It
/// is remembered as what the pass about to be made was told.
fn wish(core: &mut Core) -> Result<Wish> {
    let keep_awake = setting_is_on(core, setting::POWER_KEEP_AWAKE)?;
    let only_while_working = only_while_working(core)?;
    let followed = keep_awake && only_while_working;
    if !followed {
        core.host.power.work.reset();
    }
    core.host.power.work.followed = followed;
    let agents = if followed {
        work::at_work(core)?
    } else {
        Agents::Idle
    };
    core.host.power.work.planned = agents;
    Ok(Wish {
        keep_awake,
        only_while_working,
        agents,
    })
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

/// `settings.set` of `power.keepAwake` or `power.keepAwakeOnlyWhileAgentsWork` (`key`): the
/// setting is stored under the Core lock when the request arrives, and only the system's lock is
/// made or let go off it. So a pass that the watch makes from then on reads the new wish, and a
/// request is never undone by a pass that read the old one.
///
/// A request whose pass was overtaken, by a later one or by its own lateness, answers all the
/// same: the setting is stored, and the watch is woken to bring the lock to it.
pub(crate) fn set(
    core: &mut Core,
    connection: &str,
    params: &Value,
    key: &str,
    asked: bool,
) -> Result<Outcome> {
    let floor = floor(core)?;
    let result = core.store_setting(connection, params, key, &json!(asked))?;
    // What the settings are now, not what this request said: a request that is replayed (the same
    // idempotency key) gets its first answer and stores nothing, so it must not bring back the
    // wish it had.
    let wish = self::wish(core)?;
    let turn = Turn::issue(&core.host.power);
    let number = turn.number;
    Ok(Outcome::Offload(Offload::new(
        "The system took too long to change the wake lock",
        SYSTEM_WAIT,
        move || pass(&turn, wish, floor),
        move |core, found| {
            match found {
                Ok(Some(pass)) if core.host.power.is_newest(pass.number) => {
                    // The setting is stored, so the reply is the stored setting whatever happens
                    // here; the state carries a failure.
                    match record(core, &pass) {
                        Ok(Recorded::Done) => (),
                        Ok(Recorded::Failed(kind)) => {
                            log::event("engine.keep_awake_failed", &[("kind", &kind)]);
                        }
                        Ok(Recorded::Dropped) => core.host.power.reconcile_soon(),
                        Err(error) => {
                            log::failure("engine.keep_awake_record_failed", &error);
                            core.host.power.reconcile_soon();
                        }
                    }
                }
                Ok(_) => core.host.power.wake.notify_one(),
                Err(error) => {
                    log::event(
                        "engine.keep_awake_failed",
                        &[("kind", &error.failure_kind())],
                    );
                    if core.host.power.is_newest(number) {
                        core.host.power.reconcile_soon();
                    } else {
                        core.host.power.wake.notify_one();
                    }
                }
            }
            Ok(Outcome::Reply(result))
        },
    )))
}

/// The pass the watch makes next, from the state under the Core lock.
fn plan(core: &mut Core) -> Result<(Turn, Wish, i64, Arc<Notify>)> {
    let wish = wish(core)?;
    Ok((
        Turn::issue(&core.host.power),
        wish,
        floor(core)?,
        Arc::clone(&core.host.power.wake),
    ))
}

/// What one round of the watch came to.
struct Round {
    /// What to wait on before the next round, when the round got far enough to say.
    wake: Option<Arc<Notify>>,
    /// The kind of a failure that is to be logged.
    to_log: Option<String>,
    /// The engine is ending: there is no next round.
    closed: bool,
}

/// One round of the watch: looks, decides, asks the system off the Core lock, and records. An
/// error of the round is the round's failure, not the watch's end: the battery floor is still to
/// be enforced when the store answers again.
async fn round(core: &Shared, failures: &mut Streak) -> Round {
    match reconcile(core, failures).await {
        Ok(round) => round,
        Err(error) => {
            let kind = error.failure_kind();
            Round {
                wake: None,
                to_log: failures.fail(&kind).then_some(kind),
                closed: false,
            }
        }
    }
}

async fn reconcile(core: &Shared, failures: &mut Streak) -> Result<Round> {
    let (turn, wish, floor, wake) = core_lock::with(core, "keep_awake", plan).await?;
    let closed = Arc::clone(&turn.closed);
    let found = tokio::task::spawn_blocking(move || pass(&turn, wish, floor)).await;
    // Letting go for lack of work says nothing of whether the system would take the lock, so it
    // does not end a streak of refusals: the next burst of work would log the same one again.
    let idle = matches!(
        &found,
        Ok(Ok(Some(pass))) if pass.want.is_idle()
    );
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
            if !idle {
                failures.succeed();
            }
            None
        }
        Ok(Recorded::Failed(kind)) | Err(kind) => failures.fail(&kind).then_some(kind),
    };
    Ok(Round {
        wake: Some(wake),
        to_log,
        closed: closed.load(Ordering::SeqCst),
    })
}

/// Keeps the lock in step with the setting and the power source until the engine ends. A failure
/// that repeats is logged at its first round and when its kind changes (`Streak`), and no failure
/// ends the watch.
pub(crate) async fn watch(core: Shared) {
    let mut failures = Streak::once();
    let mut wake: Option<Arc<Notify>> = None;
    loop {
        let round = round(&core, &mut failures).await;
        if let Some(kind) = round.to_log {
            log::event("engine.keep_awake_failed", &[("kind", &kind)]);
        }
        if round.closed {
            return;
        }
        wake = round.wake.or(wake);
        match &wake {
            Some(wake) => {
                tokio::select! {
                    () = tokio::time::sleep(POLL) => {}
                    () = wake.notified() => {}
                }
            }
            None => tokio::time::sleep(POLL).await,
        }
    }
}

/// Lets go of the lock when the engine ends, within [`RELEASE_WAIT`]. The state is dropped with
/// the last `Arc` of the Core, which is later than the end of the engine's tasks and not a thing to
/// rely on for a lock that changed the system (the lid action of Windows is put back by the drop
/// of the hold). The engine is marked closed first, so that no pass of the watch, which is
/// detached and may be in its timer, holds the lock again.
pub(crate) async fn release(core: &Shared) {
    release_within(core, RELEASE_WAIT).await;
}

async fn release_within(core: &Shared, wait: Duration) {
    let released = tokio::time::timeout(wait, async {
        let (port, socket) = core_lock::with(core, "keep_awake", |core| {
            core.host.power.closed.store(true, Ordering::SeqCst);
            Ok((
                core.host.power.port.clone(),
                core.host.power.helper_socket.clone(),
            ))
        })
        .await?;
        tokio::task::spawn_blocking(move || {
            port.with(|port| {
                // Letting go asks nothing of the helper: its connection ends with the hold.
                let helper = Helper {
                    socket: &socket,
                    floor_percent: 0,
                };
                Ok(port.apply(false, helper))
            })
        })
        .await
        .map_err(|error| {
            errors::internal(if error.is_panic() {
                "The release panicked"
            } else {
                "The release was cancelled"
            })
        })?
    })
    .await;
    let Ok(released) = released else {
        return log::event("engine.keep_awake_release_failed", &[("kind", "timeout")]);
    };
    match released {
        Ok(Ok(_)) => {}
        Ok(Err(error)) => log::failure("engine.keep_awake_release_failed", &error),
        Err(error) => log::failure("engine.keep_awake_release_failed", &error),
    }
}

#[cfg(test)]
mod tests;
