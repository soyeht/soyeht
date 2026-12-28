//! Delays and deduplicates approval presses so a fresh or replaced card cannot be answered by a
//! stray double-click or a press that began on an earlier request (contract 04).

use soyeht_protocol::client_policy::APPROVAL_ARMS_MS;
use std::{
    collections::{HashMap, HashSet},
    time::{Duration, Instant},
};

/// How long an approval card must stay on screen before a press can answer it.
pub(crate) const ARMS_AFTER: Duration = Duration::from_millis(APPROVAL_ARMS_MS);

/// Which drawn approval card a timer entry and a press belong to.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) enum Approval {
    Permission(String),
    Elicitation(String),
    Trust(String),
    Pairing(String),
}

struct Entry {
    shown_at: Instant,
    answered: bool,
}

/// Tracks when each visible approval card was first drawn and whether an answer was already sent.
#[derive(Default)]
pub(crate) struct Approvals {
    entries: HashMap<Approval, Entry>,
    seen: HashSet<Approval>,
}

impl Approvals {
    /// Starts a new frame so cards absent from it are forgotten at [`Self::end_frame`].
    pub(crate) fn begin_frame(&mut self) {
        self.seen.clear();
    }

    /// Marks `target` as drawn in this frame; redrawing an already visible card keeps its start.
    pub(crate) fn shown(&mut self, target: Approval, now: Instant) {
        self.entries.entry(target.clone()).or_insert(Entry {
            shown_at: now,
            answered: false,
        });
        self.seen.insert(target);
    }

    /// Forgets cards not drawn in this frame so returning to them arms them afresh.
    pub(crate) fn end_frame(&mut self) {
        self.entries.retain(|target, _| self.seen.contains(target));
    }

    /// True once `target` has been continuously drawn for [`ARMS_AFTER`] without being answered.
    pub(crate) fn may_answer(&self, target: &Approval, now: Instant) -> bool {
        self.entries.get(target).is_some_and(|entry| {
            !entry.answered && now.saturating_duration_since(entry.shown_at) >= ARMS_AFTER
        })
    }

    /// Blocks further answers for `target` after an answer has been queued for the engine.
    pub(crate) fn mark_answered(&mut self, target: &Approval) {
        if let Some(entry) = self.entries.get_mut(target) {
            entry.answered = true;
        }
    }

    /// Lets unanswered cards be answered again after a connection loss or failed send.
    pub(crate) fn allow_retry(&mut self) {
        for entry in self.entries.values_mut() {
            entry.answered = false;
        }
    }
}
