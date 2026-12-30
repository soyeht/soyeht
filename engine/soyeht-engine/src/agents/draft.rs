//! The hold a person's unsent text puts on the queue of a pane (contract 03, R21).
//!
//! A client says it holds a draft again every `draftBeatMs` for as long as the text is unsent.
//! Only what clients see is stored and published: the hold beginning, and it ending, by
//! `active: false` or because the reports stopped. A report that renews a running hold moves its
//! deadline in memory and nothing else.
//!
//! [`State::draft_until_ms`] is not zero from the begin to the end of a hold that clients were
//! told of, which is how the end of one whose reports stopped is found.

use super::{
    Changes,
    state::{Phase, State},
};
use crate::{
    core::Core,
    errors::{self, Result},
    tick_due::Next,
};
use serde_json::json;
use soyeht_platform::log::{self, Failure as _};

/// How long one report holds the queue.
const HOLD_MS: i64 = 10_000;

/// Whether a draft deadline is still running at `now_ms`: past it, or further away than one hold,
/// is over.
fn held(until_ms: i64, now_ms: i64) -> bool {
    until_ms != 0 && until_ms > now_ms && until_ms.saturating_sub(now_ms) <= HOLD_MS
}

impl State {
    /// Whether a draft hold is still running at `now_ms`.
    pub(crate) fn draft_held(&self, now_ms: i64) -> bool {
        held(self.draft_until_ms, now_ms)
    }

    /// Applies a report of the person's draft. Whether what clients see changes.
    pub(crate) fn report_draft(&mut self, active: bool, now_ms: i64) -> bool {
        let told = if active {
            held(self.draft_until_ms, now_ms)
        } else {
            self.draft_until_ms != 0
        };
        self.draft_until_ms = if active { now_ms + HOLD_MS } else { 0 };
        told != active
    }

    /// Ends the hold of a draft whose reports stopped. Whether there was one to end.
    pub(super) fn expire_draft(&mut self, now_ms: i64) -> bool {
        let expired = self.draft_until_ms != 0 && !held(self.draft_until_ms, now_ms);
        if expired {
            self.draft_until_ms = 0;
        }
        expired
    }

    /// Holds the draft of a restored checkpoint for one full period. The reports that renewed it
    /// were not stored, so the stored deadline is older than the last of them.
    pub(crate) fn restart_draft_hold(&mut self, now_ms: i64) {
        if self.draft_until_ms != 0 {
            self.draft_until_ms = now_ms + HOLD_MS;
        }
    }
}

/// The panes whose hold must end, with its deadline and the pace of ending it while that fails.
fn holds(core: &Core) -> impl Iterator<Item = (&String, i64, &super::idle::Retry)> {
    core.agents
        .iter()
        .filter(|(pane, agent)| {
            agent.state.draft_until_ms != 0
                && core.panes.get(*pane).is_some_and(|p| !p.stored.closed)
        })
        .map(|(pane, agent)| (pane, agent.state.draft_until_ms, &agent.idle.draft_end))
}

/// The tick must run when a hold runs out.
pub(crate) fn due(core: &Core, next: &mut Next, now_ms: i64) {
    for (_, until, retry) in holds(core) {
        if held(until, now_ms) {
            next.at_ms(now_ms, until);
        } else {
            retry.due(next, now_ms);
        }
    }
}

/// Ends the holds whose reports stopped, and lets their queues go on.
pub(crate) fn expire(core: &mut Core) -> Result<()> {
    let now = core.now_ms();
    let expired: Vec<String> = holds(core)
        .filter(|(_, until, retry)| !held(*until, now) && retry.is_due(now))
        .map(|(pane, _, _)| pane.clone())
        .collect();
    let mut result = Ok(());
    for pane in expired {
        result = result.and(expire_hold(core, &pane));
    }
    result
}

/// Ends one hold that ran out. A failure is tried again at a growing pace, and logged once for
/// each kind.
fn expire_hold(core: &mut Core, pane: &str) -> Result<()> {
    let ended = end_hold(core, pane);
    let now = core.now_ms();
    if let (Err(error), Some(agent)) = (&ended, core.agents.get_mut(pane))
        && agent.idle.draft_end.failed(now, &error.failure_kind())
    {
        log::failure("engine.draft_end_failed", error);
    }
    // A process that is gone is recovered and a failure of this pane alone stops it, as in its
    // poll.
    core.settle_agent_poll(pane, ended)
}

/// Keeps the deadline of a hold that clients already see, or of none: nothing to store.
pub(super) fn keep_deadline(core: &mut Core, pane: &str, until_ms: i64) -> Result<()> {
    let now = core.now_ms();
    let running = errors::invariant(core.agents.get_mut(pane), "Agent runtime disappeared")?;
    // A rest that ends with the hold is worked out again, from the new end.
    if running.state.held_until(now).is_some() {
        running.idle.touch();
    }
    running.state.draft_until_ms = until_ms;
    Ok(())
}

fn end_hold(core: &mut Core, pane: &str) -> Result<()> {
    let runs = core.ptyd.is_some()
        && !core.capture_restore_pending(pane)
        && core.pane(pane)?.stored.instance_id.is_some()
        && core.agents.require(pane)?.state.phase != Phase::Faulted;
    if runs {
        // The pass every queued prompt starts from, with what comes ahead of a start, such as
        // the mode ceiling. A prompt it starts says in its event that the hold ended.
        core.advance_pass(pane)?;
    }
    let mut state = core.agent_state(pane)?;
    // There was no pass, or it went to something that comes first.
    if state.expire_draft(core.now_ms()) {
        commit_ended(core, pane, state)?;
    }
    Ok(())
}

/// Stores and publishes the end of a hold that no prompt's start announces.
pub(super) fn commit_ended(core: &mut Core, pane: &str, state: State) -> Result<()> {
    let mut changes = Changes::default();
    changes
        .events
        .push(super::methods::queued(pane, &state, core.now_ms(), None)?);
    let saved = core.pane(pane)?.stored.clone();
    core.commit_agent(saved, state, changes, None, json!({}))?;
    Ok(())
}

#[cfg(test)]
mod tests;
