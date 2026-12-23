//! When an agent is at work (contract 27, section 7), for the mode that keeps the computer awake
//! only then.
//!
//! An agent pane is at work while its turn is open and does not wait for the person, while a
//! queued prompt, a harness switch or the start of its process is under way, and while helpers it
//! started go on. A move of a session is work too. A pane that waits for the person keeps the
//! computer awake for a bounded time, so that it can still be answered from another device. A
//! terminal pane that runs a harness reports no turn, so its sign of work is what it prints: a
//! harness draws all the while it works and is still at its prompt. After the work the lock is
//! kept for the grace, so the computer does not sleep between two turns.
//!
//! Nothing here is read on a period of its own: the tick, which every change of a pane raises,
//! asks ([`observe`]), and the end of each wait is one of its deadlines ([`State::due`]).

use super::{State, policy::Agents};
use crate::{
    agents::{questions, state::Phase, subagents},
    core::Core,
    errors::{self, Result},
    model::RunningPane,
    ports::StorePort,
    tick_due::Next,
};
use soyeht_protocol::{PaneState, PowerPauseReason, PowerState, limits};
use std::{
    collections::{BTreeMap, BTreeSet},
    time::Duration,
};

/// What the engine remembers of the agents' work. The times are in the engine's clock.
#[derive(Debug)]
pub(super) struct Work {
    /// How long the lock is kept after the last sign of work.
    grace_ms: i64,
    /// How long a pane that waits for the person keeps the computer awake.
    waiting_hold_ms: i64,
    /// The lock is asked for only while an agent works: the two settings, as last read.
    pub(super) followed: bool,
    /// The last sign of work, but for what a terminal harness prints.
    last_ms: Option<i64>,
    /// The last print of a terminal harness, which is work for the grace: nothing tells its end.
    printed_ms: Option<i64>,
    /// Whether an agent was at work when last looked, so that the grace counts from the look
    /// that found it stopped.
    working: bool,
    /// The agent panes with a question for the person, and when the oldest open one of each was
    /// asked.
    waiting: BTreeMap<String, i64>,
    /// What the last pass that was planned was told of the agents.
    pub(super) planned: Agents,
}

impl Work {
    /// The contract's times, or the grace a test gives in place of the contract's.
    pub(super) fn new(grace: Option<Duration>) -> Self {
        let grace = grace.unwrap_or(Duration::from_secs(limits::POWER_AGENT_GRACE_SEC as u64));
        Self {
            grace_ms: i64::try_from(grace.as_millis()).unwrap_or(i64::MAX),
            waiting_hold_ms: limits::POWER_AGENT_WAITING_HOLD_SEC as i64 * 1000,
            followed: false,
            last_ms: None,
            printed_ms: None,
            working: false,
            waiting: BTreeMap::new(),
            planned: Agents::Idle,
        }
    }

    /// When each reason to keep the computer awake runs out if nothing changes.
    fn ends(&self) -> impl Iterator<Item = i64> + '_ {
        let signs = self.last_ms.into_iter().chain(self.printed_ms);
        let waits = self.waiting.values();
        signs
            .map(|sign| sign.saturating_add(self.grace_ms))
            .chain(waits.map(|since| since.saturating_add(self.waiting_hold_ms)))
    }

    /// Takes what was just seen and says what the agents are at. `answered` says that a pane
    /// stopped waiting while it still kept the computer awake, which the grace follows.
    fn see(&mut self, working: bool, answered: bool, now: i64) -> Agents {
        if working || self.working || answered {
            self.last_ms = Some(now);
        }
        self.working = working;
        let printing = self
            .printed_ms
            .is_some_and(|printed| now.saturating_sub(printed) < self.grace_ms);
        if working || printing {
            return Agents::Working;
        }
        // The computer is kept until the last of the reasons runs out.
        match self.ends().filter(|end| *end > now).max() {
            Some(until_ms) => Agents::Lingering { until_ms },
            None => Agents::Idle,
        }
    }
}

impl State {
    /// Whether the mode has to know which terminals run a harness: it is the one asked for, and
    /// what an agent does can still make a difference to the lock. At the battery floor, or on a
    /// system that cannot be held, it cannot.
    pub(crate) fn scans_terminals(&self) -> bool {
        let settled = matches!(
            (&self.status.state, &self.status.paused_reason),
            (PowerState::Unsupported, _)
                | (
                    PowerState::Paused,
                    Some(PowerPauseReason::BatteryFloor | PowerPauseReason::BatteryOnly)
                )
        );
        self.work.followed && !settled
    }

    /// Turns the mode on as the settings would, for a test of what else it turns on.
    #[cfg(test)]
    pub(crate) fn follow_work(&mut self) {
        self.work.followed = true;
    }

    /// The next end of a wait, at which the tick looks again.
    pub(crate) fn due(&self, next: &mut Next, now: i64) {
        if self.work.followed
            && self.work.planned != Agents::Idle
            && let Some(end) = self.work.ends().filter(|end| *end > now).min()
        {
            next.at_ms(now, end);
        }
    }
}

/// Whether one of the helpers of the pane `id`, which waits for the person, is not one that asks.
fn helper_goes_on(core: &Core, id: &str, state: &crate::agents::state::State) -> Result<bool> {
    let open = core
        .store
        .agent_open_requests(id)
        .map_err(errors::storage)?;
    let asking: BTreeSet<&str> = open
        .iter()
        .filter(|request| questions::asks_the_person(&request.method))
        .filter_map(|request| request.params.get("sessionId")?.as_str())
        .collect();
    Ok(subagents::any_running_besides(state, &asking))
}

/// Whether the pane `id` is an agent's at work now.
fn pane_is_working(core: &Core, id: &str, running: &RunningPane) -> Result<bool> {
    let pane = &running.stored.pane;
    let Some(agent) = core.agents.get(id) else {
        return Ok(false);
    };
    // A dead pane has no process, so nothing it left behind goes on.
    if running.stored.closed || pane.state == PaneState::Dead {
        return Ok(false);
    }
    let state = &agent.state;
    let waiting = pane.state == PaneState::WaitingForYou;
    if subagents::any_running(state) && (!waiting || helper_goes_on(core, id, state)?) {
        return Ok(true);
    }
    if waiting {
        return Ok(false);
    }
    let goes_on = !matches!(state.phase, Phase::Faulted | Phase::NeedsLogin);
    if goes_on && (state.active.is_some() || state.queued_work() || state.harness_switch.is_some())
    {
        return Ok(true);
    }
    // The process is being started, which installs its adapter first when it has to.
    let job = crate::process_start::pane_start_job(id, &running.stored.instance_key);
    Ok(core.background.is_active(&job))
}

/// Notes when the oldest open question of each agent pane that waits was asked, and says whether
/// one was answered while it still kept the computer awake. Each question has its own hold.
fn note_waiting(core: &mut Core, now: i64) -> Result<bool> {
    let mut asked = BTreeMap::new();
    for (id, running) in &core.panes {
        let pane = &running.stored.pane;
        if running.stored.closed || pane.state != PaneState::WaitingForYou || !core.agents.has(id) {
            continue;
        }
        let open = core
            .store
            .agent_open_requests(id)
            .map_err(errors::storage)?;
        // The store gives them in the order they were asked.
        let oldest = open
            .iter()
            .find(|request| questions::asks_the_person(&request.method));
        if let Some(question) = oldest {
            let at = question
                .expires_ms
                .saturating_sub(questions::QUESTION_TIMEOUT_MS);
            asked.insert(id.clone(), at);
        }
    }
    let work = &mut core.host.power.work;
    let answered = work.waiting.iter().any(|(id, since)| {
        asked.get(id) != Some(since) && now.saturating_sub(*since) < work.waiting_hold_ms
    });
    work.waiting = asked;
    Ok(answered)
}

/// Looks at the moves and the panes and says what the agents are at.
pub(super) fn at_work(core: &mut Core) -> Result<Agents> {
    let now = core.now_ms();
    let answered = note_waiting(core, now)?;
    let mut working = crate::moves::working(core);
    for (id, running) in &core.panes {
        if working {
            break;
        }
        working = pane_is_working(core, id, running)?;
    }
    Ok(core.host.power.work.see(working, answered, now))
}

/// The tick's look: when what the agents are at is no longer what the last pass was told, the
/// watch is woken to make one.
pub(crate) fn observe(core: &mut Core) -> Result<()> {
    if !core.host.power.work.followed {
        core.host.power.work.working = false;
        core.host.power.work.waiting.clear();
        return Ok(());
    }
    if at_work(core)? != core.host.power.work.planned {
        core.host.power.wake.notify_one();
    }
    Ok(())
}

/// A step of a move that carries its data: a sign of work, though no job of the engine runs
/// between two of them.
pub(crate) fn note_work(core: &mut Core) {
    core.host.power.work.last_ms = Some(core.now_ms());
}

/// Pane `id` printed: a sign of work when it is a terminal that runs a harness.
pub(crate) fn note_output(core: &mut Core, id: &str) {
    let harness = core.terminal_harnesses.contains_key(id)
        || core
            .panes
            .get(id)
            .is_some_and(|running| running.stored.pane.terminal_harness.is_some());
    if harness && !core.agents.is_login_terminal(id) {
        core.host.power.work.printed_ms = Some(core.now_ms());
    }
}
