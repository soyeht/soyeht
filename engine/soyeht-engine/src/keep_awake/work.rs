//! When an agent is at work (contract 27, section 7), for the mode that keeps the computer awake
//! only then.
//!
//! An agent pane is at work while its turn runs and does not wait for the person, and while
//! helpers it started go on after its turn. A terminal pane that runs a harness reports no turn,
//! so its sign of work is what it prints: a harness draws all the while it works and is still at
//! its prompt. Either sign holds the lock for the grace after it, so the computer does not sleep
//! between two turns.
//!
//! Nothing here is read on a period of its own: the tick, which every change of a pane raises,
//! asks ([`observe`]), and the end of the grace is one of its deadlines ([`State::due`]).

use super::State;
use crate::{agents::subagents, core::Core, tick_due::Next};
use soyeht_protocol::{PaneState, limits::POWER_AGENT_GRACE_SEC};
use std::time::Duration;

/// What the engine remembers of the agents' work.
#[derive(Debug)]
pub(super) struct Work {
    /// The grace, in the engine's clock.
    grace_ms: i64,
    /// The lock is asked for only while an agent works: the two settings, as last read.
    pub(super) followed: bool,
    /// The last sign of work, in the engine's clock.
    last_ms: Option<i64>,
    /// Whether an agent pane was at work when last looked, so that the grace counts from the
    /// look that found it stopped.
    working: bool,
    /// What the last pass that was planned was told: an agent is at work, or in its grace.
    pub(super) planned: bool,
}

impl Work {
    /// The contract's grace, or the one a test gives in its place.
    pub(super) fn new(grace: Option<Duration>) -> Self {
        let grace = grace.unwrap_or(Duration::from_secs(POWER_AGENT_GRACE_SEC as u64));
        Self {
            grace_ms: i64::try_from(grace.as_millis()).unwrap_or(i64::MAX),
            followed: false,
            last_ms: None,
            working: false,
            planned: false,
        }
    }

    fn in_grace(&self, now: i64) -> bool {
        self.last_ms
            .is_some_and(|last| now.saturating_sub(last) < self.grace_ms)
    }

    /// Takes what was just seen and says whether the lock is wanted for work.
    fn see(&mut self, working: bool, now: i64) -> bool {
        if working || self.working {
            self.last_ms = Some(now);
        }
        self.working = working;
        self.in_grace(now)
    }
}

impl State {
    /// The end of the grace, at which the tick looks again.
    pub(crate) fn due(&self, next: &mut Next, now: i64) {
        if let Some(last) = self.work.last_ms
            && self.work.followed
            && self.work.planned
        {
            next.at_ms(now, last.saturating_add(self.work.grace_ms));
        }
    }
}

/// Whether the pane `id` is an agent's at work now.
fn pane_is_working(core: &Core, id: &str) -> bool {
    let Some(running) = core.panes.get(id) else {
        return false;
    };
    if running.stored.closed {
        return false;
    }
    let agent = core.agents.get(id).map(|running| &running.state);
    match running.stored.pane.state {
        PaneState::Working | PaneState::Cancelling => true,
        // Silent in the middle of a turn: a long command, say. With no turn open it is a session
        // that never answered, which works at nothing.
        PaneState::NoSignal => agent.is_some_and(|state| state.active.is_some()),
        // The turn ended and helpers it started go on.
        PaneState::Idle => agent.is_some_and(subagents::any_running),
        _ => false,
    }
}

/// Looks at the panes and says whether an agent is at work or in the grace after it.
pub(super) fn at_work(core: &mut Core) -> bool {
    let working = core.panes.keys().any(|id| pane_is_working(core, id));
    let now = core.now_ms();
    core.host.power.work.see(working, now)
}

/// The tick's look: when what the lock should be is no longer what the last pass was told, the
/// watch is woken to make one.
pub(crate) fn observe(core: &mut Core) {
    if !core.host.power.work.followed {
        core.host.power.work.working = false;
        return;
    }
    if at_work(core) != core.host.power.work.planned {
        core.host.power.wake.notify_one();
    }
}

/// Pane `id` printed: a sign of work when it is a terminal that runs a harness.
pub(crate) fn note_output(core: &mut Core, id: &str) {
    let harness = core.terminal_harnesses.contains_key(id)
        || core
            .panes
            .get(id)
            .is_some_and(|running| running.stored.pane.terminal_harness.is_some());
    if harness && !core.agents.is_login_terminal(id) {
        core.host.power.work.last_ms = Some(core.now_ms());
    }
}
