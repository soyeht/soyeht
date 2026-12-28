//! The target of the screen-checked typing machine: a person's `pane.view.say`, a stored message
//! to a Soyeht-started harness, or a stored message to a hand-started harness (contract 29, H2–H4).

use super::{Sight, busy, current, inbox::by_hand, left, reports_questions, sight, sight_for};
use crate::{
    core::Core,
    errors::{self, Result},
    rendered_view::look::At,
    terminal_inbox,
    terminal_status::{self, LiveReport},
    text_reduction,
};
use serde_json::Value;
use soyeht_protocol::{
    PaneState, PaneViewSayParams, RenderedViewState,
    client_policy::{RENDERED_INPUT_SUBMIT, TERMINAL_INPUT_CHUNK_BYTES},
    rendered_input,
};

/// How a stored message knows the harness's state, writes to it, and confirms its Enter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum DeliveryMode {
    /// Started by Soyeht: hooks tell state, plain writes, prompt hook confirms to `delivered`.
    ByHooks,
    /// Started by hand: OSC reports tell state, guarded writes naming `pid`, `working` report
    /// confirms to `unconfirmed` (else `needs_you`).
    ByHand {
        pid: u32,
        /// `terminal_status::non_idle_changes` at the start of the attempt (contract 29, H3).
        seen_non_idle: u64,
    },
}

/// Snapshot of state counters right after the paste is queued, to detect intervening events
/// before the Enter is written.
#[derive(Clone, Copy)]
pub(super) struct SeenMark {
    pub(super) screen_changes: Option<u64>,
    pub(super) inputs: u64,
}

/// What is typed through the screen-checked machine: a person's `pane.view.say` or a stored
/// terminal message.
pub(super) enum Target {
    Say(Said),
    Stored(Stored),
}

/// A stored terminal message on its way to its pane.
pub(super) struct Stored {
    pub(super) id: String,
    pub(super) pane_id: String,
    pub(super) text: String,
    /// The harness name the message was accepted for (contract 29, H2.1).
    pub(super) expected_harness: String,
    pub(super) mode: DeliveryMode,
}

/// A `pane.view.say` on its way.
pub(super) struct Said {
    pub(super) connection: String,
    pub(super) params: PaneViewSayParams,
    pub(super) fingerprint: String,
}

impl Said {
    /// What the first try of the message was answered with, when this is another.
    pub(super) fn told_before(&self, core: &Core) -> Result<Option<Value>> {
        core.typed_before(
            &self.connection,
            &self.params.idempotency_key,
            &self.fingerprint,
        )
    }

    fn check_view(&self, core: &Core) -> Result<()> {
        let pane_id = self.params.pane_id.as_str();
        let after = self
            .params
            .after_seq
            .parse::<u64>()
            .map_err(|_| errors::invalid("afterSeq must be a number"))?;
        let binding = super::super::record_binding(core, pane_id);
        let unchanged = core
            .rendered_views()
            .entries
            .get(pane_id)
            .is_some_and(|entry| {
                entry.epoch == self.params.epoch
                    && entry.state == RenderedViewState::Live
                    && binding.is_some_and(|binding| binding.session == entry.session)
                    && !entry.view.page(Some(after), Some(1)).reset
                    && !entry.view.asked_since(after)
            });
        unchanged
            .then_some(())
            .ok_or_else(|| errors::stale_reference("The view changed since it was read"))
    }
}

/// Why a message may not be typed into a Soyeht-started `pane_id`.
fn check_pane<'a>(core: &'a Core, pane_id: &str) -> Result<&'a soyeht_protocol::Pane> {
    let pane = super::super::terminal_pane(core, pane_id)?;
    if pane.state == PaneState::Dead {
        return Err(errors::stale_reference("The process of the pane has ended"));
    }
    let pastes = super::super::harness_of(core, pane_id)
        .and_then(soyeht_transcript::harness)
        .is_some_and(|harness| harness.prompt.bracketed_paste);
    if !reports_questions(core, pane_id) || !pastes {
        return Err(errors::terminal_only(
            "The engine does not know the screens of this harness",
        ));
    }
    if !current(core, pane_id).is_some_and(|screen| screen.started) {
        return Err(errors::terminal_only(
            "The harness is not known to be past its start",
        ));
    }
    if core.rendered_views().prompts.contains_key(pane_id) {
        return Err(errors::stale_reference("The harness waits on a question"));
    }
    Ok(pane)
}

/// Why a message may not be typed into a hand-started `stored` pane (contract 29, H2/H3).
fn check_by_hand(
    core: &Core,
    stored: &Stored,
    expected_pid: u32,
    seen_non_idle: u64,
) -> Result<()> {
    let pane = super::super::terminal_pane(core, &stored.pane_id)?;
    if pane.state == PaneState::Dead {
        return Err(errors::stale_reference("The process of the pane has ended"));
    }
    if core.rendered_views().prompts.contains_key(&stored.pane_id) {
        return Err(errors::stale_reference("The harness waits on a question"));
    }
    if terminal_inbox::held(core, pane).is_some() {
        return Err(errors::terminal_only("The harness is held"));
    }
    let same_harness = pane
        .terminal_harness
        .as_ref()
        .is_some_and(|h| text_reduction::name(&h.name) == stored.expected_harness);
    if !same_harness {
        return Err(errors::harness_busy(
            "Another program has the terminal foreground",
        ));
    }
    let reported = terminal_status::live_report(core, &stored.pane_id)
        .filter(|r| r.pid == expected_pid && r.state == LiveReport::Idle)
        .ok_or_else(busy)?;
    if terminal_status::non_idle_changes(core, &stored.pane_id) != seen_non_idle {
        return Err(busy());
    }
    if reported.at <= by_hand::entered_report_at(core, &stored.pane_id) {
        return Err(busy());
    }
    Ok(())
}

impl Target {
    pub(super) fn pane_id(&self) -> &str {
        match self {
            Self::Say(said) => &said.params.pane_id,
            Self::Stored(stored) => &stored.pane_id,
        }
    }

    pub(super) fn text(&self) -> &str {
        match self {
            Self::Say(said) => &said.params.text,
            Self::Stored(stored) => &stored.text,
        }
    }

    pub(super) fn stored_id(&self) -> Option<&str> {
        match self {
            Self::Say(_) => None,
            Self::Stored(stored) => Some(&stored.id),
        }
    }

    pub(super) fn expected_pid(&self) -> Option<u32> {
        match self {
            Self::Stored(Stored {
                mode: DeliveryMode::ByHand { pid, .. },
                ..
            }) => Some(*pid),
            _ => None,
        }
    }

    pub(super) fn is_by_hand(&self) -> bool {
        self.expected_pid().is_some()
    }

    pub(super) fn sight(&self, core: &Core) -> Option<(At, Sight)> {
        if self.is_by_hand() {
            let id = core
                .panes
                .get(self.pane_id())?
                .stored
                .pane
                .terminal_harness
                .as_ref()?
                .id
                .as_str();
            sight_for(core, self.pane_id(), id)
        } else {
            sight(core, self.pane_id())
        }
    }

    pub(super) fn check(&self, core: &Core) -> Result<()> {
        match self {
            Self::Say(said) => {
                check_pane(core, self.pane_id())?;
                said.check_view(core)
            }
            Self::Stored(stored) => match stored.mode {
                DeliveryMode::ByHooks => {
                    let pane = check_pane(core, self.pane_id())?;
                    terminal_inbox::held(core, pane)
                        .is_none()
                        .then_some(())
                        .ok_or_else(|| errors::terminal_only("The harness is held"))
                }
                DeliveryMode::ByHand { pid, seen_non_idle } => {
                    check_by_hand(core, stored, pid, seen_non_idle)
                }
            },
        }
    }

    pub(super) fn told_before(&self, core: &Core) -> Result<Option<Value>> {
        match self {
            Self::Say(said) => said.told_before(core),
            Self::Stored(_) => Ok(None),
        }
    }

    /// The paste of the message, when all the engine was told allows typing it. A pane that may
    /// hold a message left in its input line is not refused as busy for `pane.view.say`: only its
    /// screen can tell.
    pub(super) fn allowed(&self, core: &Core) -> Result<String> {
        self.check(core)?;
        if self.is_by_hand() {
            if !by_hand::quiet(core, self.pane_id()) {
                return Err(busy());
            }
        } else {
            let waits = current(core, self.pane_id()).is_some_and(|screen| screen.idle);
            let probe_left = matches!(self, Self::Say(_)) && left(core, self.pane_id());
            if !waits && !probe_left {
                return Err(busy());
            }
        }
        let paste = rendered_input::paste(self.text())
            .ok_or_else(|| errors::invalid("There is no message to type"))?;
        let most = if self.is_by_hand() {
            terminal_inbox::HAND_STARTED_PASTE_BYTES
        } else {
            TERMINAL_INPUT_CHUNK_BYTES - RENDERED_INPUT_SUBMIT.len()
        };
        if paste.len() > most {
            return Err(errors::invalid("The message is longer than one input"));
        }
        Ok(paste)
    }

    /// Why the Enter may not follow the paste, when something told or typed says so.
    pub(super) fn undisturbed(&self, core: &Core, seen: SeenMark) -> Result<()> {
        self.check(core)?;
        let quiet = if self.is_by_hand() {
            by_hand::input_count(core, self.pane_id()) == seen.inputs
        } else {
            current(core, self.pane_id()).map(|screen| screen.changes) == seen.screen_changes
        };
        quiet.then_some(()).ok_or_else(|| {
            errors::harness_busy("Something reached the harness while the message was typed")
        })
    }
}
