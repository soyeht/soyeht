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
    /// The option whose Enter or Space went down after its card armed, with no key pressed since.
    pressed: Option<(Approval, String)>,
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

    /// Forgets the press under way: any key that goes down, or repeats, anywhere in the window
    /// ends it, so a key held down answers nothing wherever it is released.
    pub(crate) fn forget_key_press(&mut self) {
        self.pressed = None;
    }

    /// Records Enter or Space going down on `option` of `target`. Returns whether it may answer:
    /// it is a new press and the card was armed before it.
    pub(crate) fn key_down(
        &mut self,
        target: &Approval,
        option: &str,
        is_held: bool,
        now: Instant,
    ) -> bool {
        let armed = !is_held && self.may_answer(target, now);
        self.pressed = armed.then(|| (target.clone(), option.to_owned()));
        armed
    }

    /// Takes the press under way and says whether it is of `option` of `target`.
    pub(crate) fn take_key_press(&mut self, target: &Approval, option: &str) -> bool {
        self.pressed
            .take()
            .is_some_and(|(card, pressed)| card == *target && pressed == option)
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
