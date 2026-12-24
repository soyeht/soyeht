//! A `pane.cancel` that arrives before the turn it is meant for (contract 04, the queue).
//!
//! `pane.prompt` puts a message in the queue and the turn begins at a later step of the agent,
//! later still while the files of the message are read. A person who presses Stop in between means
//! that message: it leaves the queue without reaching the agent and ends as a cancelled turn does.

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

/// The prompt whose turn is about to begin with nobody's word. What waits for the person is not
/// about to begin: a queue an interruption holds, work a draft holds, an agent that needs sign-in
/// or has stopped. Nor is the engine's own package cancelled here: without it the new session
/// would not know the conversation.
fn about_to_start(state: &State, now_ms: i64) -> Option<PromptItem> {
    if state.active.is_some()
        || state.queue_paused
        || matches!(state.phase, Phase::NeedsLogin | Phase::Faulted)
    {
        return None;
    }
    state
        .next_index(state.draft_until_ms > now_ms)
        .and_then(|index| state.queue.get(index))
        .filter(|prompt| !continuation::is_package(&prompt.prompt_id))
        .cloned()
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
