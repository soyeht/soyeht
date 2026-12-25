//! A `pane.cancel` that arrives before the turn it is meant for (contract 04, the queue).
//!
//! `pane.prompt` puts a message in the queue and the turn begins at a later step of the agent,
//! later still while the files of the message are read. A person who presses Stop in between means
//! that message: it leaves the queue without reaching the agent and ends as a cancelled turn does.
//! The engine's own package is not the person's to cancel: what waits behind it is held, as is what
//! waits for the pane's sign-in.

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

/// Holds what waits when a Stop finds no turn and no prompt to cancel: behind the engine's package,
/// or for the pane's sign-in. No client offers a Stop for work behind a draft or for a stopped
/// agent, so those are left alone.
fn hold_what_waits(pane: &str, state: &mut State, changes: &mut Changes) {
    // A package goes before every other prompt, so the first one says whether there is any.
    let package_next = state
        .queue
        .front()
        .is_some_and(|prompt| continuation::is_package(&prompt.prompt_id));
    let needs_sign_in =
        state.phase == Phase::NeedsLogin && state.active.is_none() && !state.queue_paused;
    let holds = needs_sign_in || (package_next && goes_on_by_itself(state));
    if holds && !state.only_packages_wait() {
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
        hold_what_waits(&pane, state, changes);
        return methods::cancel(store, &pane, state, saved, changes, now_ms, timestamp);
    };
    take_out(state, saved, changes, &prompt, now_ms)?;
    if !state.queue.is_empty() {
        state.queue_paused = true;
        changes.events.push(carried::queue_held(&pane));
    }
    questions::decide_open_of_ended_turn(store, &pane, state, changes, timestamp)?;
    end_cancelled(state, saved, changes, &prompt)?;
    leave_idle(state, saved);
    to_value(&PaneCancelResult {
        pane_id: pane,
        prompt_id: Some(prompt.prompt_id),
        cancelling: true,
    })
}

/// Cancels each prompt that waits and whose id `belongs` to what the person took away, wherever it
/// is in the queue and whatever holds it. The others stay as they are.
pub(crate) fn cancel_waiting(
    state: &mut State,
    saved: &mut StoredPane,
    changes: &mut Changes,
    now_ms: i64,
    belongs: impl Fn(&str) -> bool,
) -> Result<()> {
    // What a harness switch gave the new agent in its package comes back to the queue when that turn
    // is cancelled (`agents::carried`).
    state.carried.retain(|prompt| !belongs(&prompt.prompt_id));
    let taken: Vec<PromptItem> = state
        .queue
        .iter()
        .filter(|prompt| belongs(&prompt.prompt_id))
        .cloned()
        .collect();
    if taken.is_empty() {
        return Ok(());
    }
    for prompt in &taken {
        take_out(state, saved, changes, prompt, now_ms)?;
        end_cancelled(state, saved, changes, prompt)?;
    }
    // With nothing left there is nothing to hold; a harness switch holds the queue until it ends.
    if state.only_packages_wait() && state.harness_switch.is_none() {
        methods::resume_queue(&saved.pane.pane_id, state, changes);
    }
    if saved.pane.state == PaneState::Idle {
        leave_idle(state, saved);
    }
    Ok(())
}

/// Takes `prompt` out of the queue and into the transcript, as its start does.
fn take_out(
    state: &mut State,
    saved: &StoredPane,
    changes: &mut Changes,
    prompt: &PromptItem,
    now_ms: i64,
) -> Result<()> {
    // Before it leaves the queue, which forgets whether the transcript holds it already.
    sign_in::record_started(state, saved.pane.generation, prompt, changes)?;
    state.remove(&prompt.prompt_id)?;
    changes
        .events
        .push(methods::queued(&saved.pane.pane_id, state, now_ms, None)?);
    Ok(())
}

/// Says that `prompt` ended as a turn the person cancelled.
fn end_cancelled(
    state: &mut State,
    saved: &StoredPane,
    changes: &mut Changes,
    prompt: &PromptItem,
) -> Result<()> {
    changes.messages.push(transcript::new_message(
        state,
        saved.pane.generation,
        TranscriptRole::System,
        TranscriptKind::System,
        CANCELLED_NOTICE.into(),
        true,
    )?);
    changes.events.push(turn_ended(
        &saved.pane.pane_id,
        prompt.prompt_id.clone(),
        TurnStopReason::Cancelled,
    )?);
    // The prompt never reached the harness, so its end says nothing of the harness's setup.
    changes.setup_unaffected = true;
    Ok(())
}

/// The pane as the end of a turn leaves it; an agent that is still starting goes on starting.
fn leave_idle(state: &mut State, saved: &mut StoredPane) {
    if state.phase == Phase::Ready {
        state.has_finished_turn = true;
        saved.pane.state = PaneState::Idle;
        saved.pane.phrase = "Agent turn ended".into();
    }
}

#[cfg(test)]
mod tests;
