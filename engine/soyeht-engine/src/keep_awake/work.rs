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
    /// The last look that found an agent at work, or found that one stopped or was answered.
    last_ms: Option<i64>,
    /// The last sign of a work whose end nothing tells, which is work for the grace: a print of a
    /// terminal harness, a part of a move carried.
    unended_ms: Option<i64>,
    /// Whether an agent was at work when last looked, so that the grace counts from the look
    /// that found it stopped.
    working: bool,
    /// The agent panes that wait for the person, and what their open requests say, as last read.
    waiting: BTreeMap<String, Asks>,
    /// The store's count of written rows when `waiting` was read.
    read_at: u64,
    /// How many times the open requests of a pane were read.
    #[cfg(test)]
    reads: u64,
    /// What the last pass that was planned was told of the agents.
    pub(super) planned: Agents,
}

/// What the open requests of a pane that waits say of the person.
#[derive(Debug)]
struct Asks {
    /// When the newest open question was asked, never later than the clock as last seen.
    asked_ms: Option<i64>,
    /// The same as the store has it, which tells whether it is still that question.
    stored_ms: Option<i64>,
    /// The sessions, the pane's own or a helper's, that have a question open.
    sessions: BTreeSet<String>,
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
            unended_ms: None,
            working: false,
            waiting: BTreeMap::new(),
            read_at: 0,
            #[cfg(test)]
            reads: 0,
            planned: Agents::Idle,
        }
    }

    /// Drops remembered signs of work when the mode is not followed, so stale signs do not hold
    /// the computer awake when it is switched back on.
    pub(super) fn reset(&mut self) {
        self.last_ms = None;
        self.unended_ms = None;
        self.working = false;
        self.waiting.clear();
    }

    /// When each reason to keep the computer awake runs out if nothing changes.
    fn ends(&self) -> impl Iterator<Item = i64> + '_ {
        let signs = self.last_ms.into_iter().chain(self.unended_ms);
        let waits = self.waiting.values().filter_map(|asks| asks.asked_ms);
        signs
            .map(|sign| sign.saturating_add(self.grace_ms))
            .chain(waits.map(|asked| asked.saturating_add(self.waiting_hold_ms)))
    }

    /// Takes what was just seen and says what the agents are at. `answered` says that a pane
    /// stopped waiting while it still kept the computer awake, which the grace follows.
    fn see(&mut self, working: bool, answered: bool, now: i64) -> Agents {
        // A sign from the future counts as now, so a clock set back never lengthens a hold.
        let asked = self.waiting.values_mut().map(|asks| &mut asks.asked_ms);
        for sign in asked.chain([&mut self.last_ms, &mut self.unended_ms]) {
            *sign = sign.map(|at| at.min(now));
        }
        if working || self.working || answered {
            self.last_ms = Some(now);
        }
        self.working = working;
        let unended = self
            .unended_ms
            .is_some_and(|sign| now.saturating_sub(sign) < self.grace_ms);
        if working || unended {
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

    /// How many times the open requests of a pane were read, for a test of what a tick costs.
    #[cfg(test)]
    pub(crate) fn request_reads(&self) -> u64 {
        self.work.reads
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

/// Whether the pane `id` is an agent's at work now.
fn pane_is_working(core: &Core, id: &str, running: &RunningPane) -> bool {
    let pane = &running.stored.pane;
    let Some(agent) = core.agents.get(id) else {
        return false;
    };
    // A dead pane has no process, so nothing it left behind goes on.
    if running.stored.closed || pane.state == PaneState::Dead {
        return false;
    }
    let state = &agent.state;
    let waiting = pane.state == PaneState::WaitingForYou;
    if waiting {
        // Under a parent that waits, a helper goes on unless it is one that asks.
        let asks = core.host.power.work.waiting.get(id);
        return match asks {
            Some(asks) => subagents::any_running_besides(state, &asks.sessions),
            None => subagents::any_running(state),
        };
    }
    if subagents::any_running(state) {
        return true;
    }
    let goes_on = !matches!(state.phase, Phase::Faulted | Phase::NeedsLogin);
    if goes_on && (state.active.is_some() || state.queued_work() || state.harness_switch.is_some())
    {
        return true;
    }
    // The process is being started, which installs its adapter first when it has to.
    let job = crate::process_start::pane_start_job(id, &running.stored.instance_key);
    core.background.is_active(&job)
}

/// What the open requests of the pane `id` say of the person.
fn read_asks(core: &Core, id: &str) -> Result<Asks> {
    let open = core
        .store
        .agent_open_requests(id)
        .map_err(errors::storage)?;
    // The store gives them in the order they were asked.
    let questions: Vec<_> = open
        .iter()
        .filter(|request| questions::asks_the_person(&request.method))
        .collect();
    let asked_ms = questions.last().map(|newest| {
        newest
            .expires_ms
            .saturating_sub(questions::QUESTION_TIMEOUT_MS)
    });
    let sessions = questions
        .iter()
        .filter_map(|request| Some(request.params.get("sessionId")?.as_str()?.to_owned()))
        .collect();
    Ok(Asks {
        asked_ms,
        stored_ms: asked_ms,
        sessions,
    })
}

/// Notes what the open requests of each agent pane that waits say, and says whether a question was
/// answered while it still kept the computer awake. Each question has its own hold.
///
/// Every tick comes here, so the rows are read only when one was written or another pane waits.
fn note_waiting(core: &mut Core, now: i64) -> Result<bool> {
    let panes: BTreeSet<&String> = core
        .panes
        .iter()
        .filter(|(id, running)| {
            !running.stored.closed
                && running.stored.pane.state == PaneState::WaitingForYou
                && core.agents.has(id)
        })
        .map(|(id, _)| id)
        .collect();
    let written = core.store.change_counter();
    let known = &core.host.power.work;
    if known.read_at == written && known.waiting.keys().eq(panes.iter().copied()) {
        return Ok(false);
    }
    let mut waiting = BTreeMap::new();
    for id in panes {
        let mut asks = read_asks(core, id)?;
        if let Some(previous) = core.host.power.work.waiting.get(id)
            && previous.stored_ms == asks.stored_ms
        {
            asks.asked_ms = previous.asked_ms;
        }
        waiting.insert(id.clone(), asks);
    }
    let work = &mut core.host.power.work;
    #[cfg(test)]
    {
        work.reads += waiting.len() as u64;
    }
    let answered = work.waiting.iter().any(|(id, asks)| {
        asks.asked_ms.is_some_and(|asked| {
            now.saturating_sub(asked) < work.waiting_hold_ms
                && waiting.get(id).and_then(|next| next.stored_ms) != asks.stored_ms
        })
    });
    work.waiting = waiting;
    work.read_at = written;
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
        working = pane_is_working(core, id, running);
    }
    Ok(core.host.power.work.see(working, answered, now))
}

/// The tick's look: when what the agents are at is no longer what the last pass was told, the
/// watch is woken to make one.
pub(crate) fn observe(core: &mut Core) -> Result<()> {
    if !core.host.power.work.followed {
        core.host.power.work.reset();
        return Ok(());
    }
    if at_work(core)? != core.host.power.work.planned {
        core.host.power.wake.notify_one();
    }
    Ok(())
}

/// A step of a move that carries its data: a sign of work, though no job of the engine runs
/// between two of them. It reads as work for the grace, so that the steps of one move change what
/// the clients are told once, not once each.
pub(crate) fn note_work(core: &mut Core) {
    if core.host.power.work.followed {
        core.host.power.work.unended_ms = Some(core.now_ms());
    }
}

/// Pane `id` printed: a sign of work when it is a terminal that runs a harness.
pub(crate) fn note_output(core: &mut Core, id: &str) {
    if !core.host.power.work.followed {
        return;
    }
    let harness = core.terminal_harnesses.contains_key(id)
        || core
            .panes
            .get(id)
            .is_some_and(|running| running.stored.pane.terminal_harness.is_some());
    if harness && !core.agents.is_login_terminal(id) {
        core.host.power.work.unended_ms = Some(core.now_ms());
    }
}
