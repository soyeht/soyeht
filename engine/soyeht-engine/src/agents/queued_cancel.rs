//! A `pane.cancel` that arrives before the turn it is meant for (contract 04, the queue).
//!
//! `pane.prompt` puts a message in the queue and the turn begins at a later step of the agent,
//! later still while the files of the message are read. A person who presses Stop in between means
//! that message: it leaves the queue without reaching the agent and ends as a cancelled turn does.
//! The engine's own package is not the person's to cancel: what waits behind it is held.

use super::{
    Changes, carried, continuation, methods, questions, sign_in,
    state::{Phase, State},
    transcript,
};
use crate::{
    errors::Result,
    model::{StoredPane, to_value, turn_ended},
    ports::StorePort,
};
use serde_json::Value;
use soyeht_protocol::{
    PaneCancelResult, PaneState, PromptItem, TranscriptKind, TranscriptRole, TurnStopReason,
};

/// What the transcript says after a turn the person cancelled.
pub(super) const CANCELLED_NOTICE: &str = "Turn cancelled by the user.";

impl State {
    /// The messages that wait. The engine's own packages are none: no client lists, counts or
    /// removes them, and an interruption does not hold a queue for them.
    pub(super) fn waiting_messages(&self) -> impl Iterator<Item = &PromptItem> {
        self.queue
            .iter()
            .filter(|prompt| !continuation::is_package(&prompt.prompt_id))
    }

    pub(super) fn only_packages_wait(&self) -> bool {
        self.waiting_messages().next().is_none()
    }
}

/// Whether the queue goes on with nobody's word: no turn runs, and nothing waits for the person, as
/// a queue an interruption holds and an agent that needs sign-in or has stopped do.
fn goes_on_by_itself(state: &State) -> bool {
    state.active.is_none()
        && !state.queue_paused
        && !matches!(state.phase, Phase::NeedsLogin | Phase::Faulted)
}

/// The prompt whose turn is about to begin. Work a draft holds is not about to, and the engine's own
/// package is not cancelled: without it the new session would not know the conversation.
fn about_to_start(state: &State, now_ms: i64) -> Option<PromptItem> {
    if !goes_on_by_itself(state) {
        return None;
    }
    state
        .next_index(state.draft_until_ms > now_ms)
        .and_then(|index| state.queue.get(index))
        .filter(|prompt| !continuation::is_package(&prompt.prompt_id))
        .cloned()
}

/// Holds the queue when the engine's package is next and anything else waits behind it.
fn hold_behind_package(pane: &str, state: &mut State, changes: &mut Changes) {
    // A package goes before every other prompt, so the first one says whether there is any.
    let package_next = state
        .queue
        .front()
        .is_some_and(|prompt| continuation::is_package(&prompt.prompt_id));
    if goes_on_by_itself(state) && package_next && !state.only_packages_wait() {
        state.queue_paused = true;
        changes.events.push(carried::queue_held(pane));
    }
}

/// `pane.cancel`: cancels the turn that runs or, when none does, the prompt that is about to
/// start. The second leaves what the start, the cancel and the end of a turn leave, in that order.
pub(super) fn pane_cancel(
    store: &impl StorePort,
    state: &mut State,
    saved: &mut StoredPane,
    changes: &mut Changes,
    (now_ms, timestamp): (i64, &str),
) -> Result<Value> {
    let pane = saved.pane.pane_id.clone();
    let Some(prompt) = about_to_start(state, now_ms) else {
        hold_behind_package(&pane, state, changes);
        return methods::cancel(store, &pane, state, saved, changes, now_ms, timestamp);
    };
    let generation = saved.pane.generation;
    // Before it leaves the queue, which forgets whether the transcript holds it already.
    sign_in::record_started(state, generation, &prompt, changes)?;
    state.remove(&prompt.prompt_id)?;
    changes
        .events
        .push(methods::queued(&pane, state, now_ms, None)?);
    if !state.queue.is_empty() {
        state.queue_paused = true;
        changes.events.push(carried::queue_held(&pane));
    }
    questions::decide_open_of_ended_turn(store, &pane, state, changes, timestamp)?;
    changes.messages.push(transcript::new_message(
        state,
        generation,
        TranscriptRole::System,
        TranscriptKind::System,
        CANCELLED_NOTICE.into(),
        true,
    )?);
    changes.events.push(turn_ended(
        &pane,
        prompt.prompt_id.clone(),
        TurnStopReason::Cancelled,
    )?);
    // The prompt never reached the harness, so its end says nothing of the harness's setup.
    changes.setup_unaffected = true;
    // An agent that is still starting goes on starting.
    if state.phase == Phase::Ready {
        state.has_finished_turn = true;
        saved.pane.state = PaneState::Idle;
        saved.pane.phrase = "Agent turn ended".into();
    }
    to_value(&PaneCancelResult {
        pane_id: pane,
        prompt_id: Some(prompt.prompt_id),
        cancelling: true,
    })
}

#[cfg(test)]
mod tests;
