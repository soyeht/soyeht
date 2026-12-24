//! The hold a person's unsent text puts on the queue of a pane (contract 03, R21).
//!
//! A client says it holds a draft again every `draftBeatMs` for as long as the text is unsent.
//! Only what clients see is stored and published: the hold beginning, and it ending, by
//! `active: false` or because the reports stopped. A report that renews a running hold moves its
//! deadline in memory and nothing else.
//!
//! [`State::draft_until_ms`] is not zero from the begin to the end of a hold that clients were
//! told of, which is how the end of one whose reports stopped is found.

use super::{Changes, state::State};
use crate::{
    core::Core,
    errors::{self, Result},
    tick_due::Next,
};
use serde_json::json;

/// How long one report holds the queue.
const HOLD_MS: i64 = 10_000;

impl State {
    /// Applies a report of the person's draft. Whether what clients see changes.
    pub(crate) fn report_draft(&mut self, active: bool, now_ms: i64) -> bool {
        let told = if active {
            self.draft_until_ms > now_ms
        } else {
            self.draft_until_ms != 0
        };
        self.draft_until_ms = if active { now_ms + HOLD_MS } else { 0 };
        told != active
    }

    /// Ends the hold of a draft whose reports stopped. Whether there was one to end.
    pub(super) fn expire_draft(&mut self, now_ms: i64) -> bool {
        let expired = self.draft_until_ms != 0 && self.draft_until_ms <= now_ms;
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

/// The deadline of each hold, by pane.
fn holds(core: &Core) -> impl Iterator<Item = (&String, i64)> {
    core.agents
        .iter()
        .filter(|(pane, agent)| {
            agent.state.draft_until_ms != 0
                && core.panes.get(*pane).is_some_and(|p| !p.stored.closed)
        })
        .map(|(pane, agent)| (pane, agent.state.draft_until_ms))
}

/// The tick must run when a hold runs out.
pub(crate) fn due(core: &Core, next: &mut Next, now_ms: i64) {
    for (_, until) in holds(core) {
        next.at_ms(now_ms, until);
    }
}

/// Ends the holds whose reports stopped, and lets their queues go on.
pub(crate) fn expire(core: &mut Core) -> Result<()> {
    let now = core.now_ms();
    let expired: Vec<String> = holds(core)
        .filter(|(_, until)| *until <= now)
        .map(|(pane, _)| pane.clone())
        .collect();
    for pane in expired {
        let ended = core.end_draft_hold(&pane);
        core.settle_agent_poll(&pane, ended)?;
    }
    Ok(())
}

impl Core {
    /// Keeps the deadline of a hold that clients already see, or of none: nothing to store.
    pub(super) fn keep_draft_deadline(&mut self, pane: &str, until_ms: i64) -> Result<()> {
        let running = errors::invariant(self.agents.get_mut(pane), "Agent runtime disappeared")?;
        running.state.draft_until_ms = until_ms;
        Ok(())
    }

    fn end_draft_hold(&mut self, pane: &str) -> Result<()> {
        let mut state = self.agent_state(pane)?;
        let runs = self.ptyd.is_some()
            && !self.capture_restore_pending(pane)
            && self.pane(pane)?.stored.instance_id.is_some();
        if runs {
            // The prompt the draft held starts in the same commit, whose event says both.
            return self.start_next_prompt(pane, state);
        }
        state.expire_draft(self.now_ms());
        self.commit_draft_ended(pane, state)
    }

    /// Stores and publishes the end of a hold that no prompt's start announces.
    pub(super) fn commit_draft_ended(&mut self, pane: &str, state: State) -> Result<()> {
        let mut changes = Changes::default();
        changes
            .events
            .push(super::methods::queued(pane, &state, self.now_ms(), None)?);
        let saved = self.pane(pane)?.stored.clone();
        self.commit_agent(saved, state, changes, None, json!({}))?;
        Ok(())
    }
}

#[cfg(test)]
mod tests;
