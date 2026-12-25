//! The queued prompts a harness switch gave its new agent inside the continuation package.
//!
//! The switch commits when the new agent takes the package, which is before the agent has answered
//! anything (ADR 0226). So these prompts leave the queue at the commit, where they would run a
//! second time, and wait here until the turn that answers the package ends. A turn that ends with
//! an answer has answered them. One that does not (an error, a refusal, an interruption, a process
//! that was lost) gives them back to the front of the queue, in their order, and holds the queue:
//! the agent may have acted on a part of them, so the person decides whether they run.
//!
//! The commit that takes them out of the queue writes them to the transcript, so that the person
//! sees them while the new agent works on them (contract 04, R17). One that comes back keeps that
//! row, and gets no second one when it runs.

use super::{Changes, early_rows, methods, state::State};
use crate::errors::Result;
use serde_json::{Value, json};
use soyeht_protocol::{TurnStopReason, event, limits};

impl State {
    /// Takes the queued prompts `ids` out of the queue until the turn that got them ends. Any
    /// note that the transcript holds one of them stays, for a prompt that comes back.
    pub(super) fn carry(&mut self, ids: &[String]) -> Result<()> {
        if ids.is_empty() {
            return Ok(());
        }
        self.changed_queue()?;
        let (carried, queue): (Vec<_>, Vec<_>) = std::mem::take(&mut self.queue)
            .into_iter()
            .partition(|prompt| ids.contains(&prompt.prompt_id));
        self.queue = queue.into();
        self.carried = carried;
        Ok(())
    }

    /// Whether the queue takes no more prompts. The carried ones count: they may come back.
    pub(crate) fn queue_is_full(&self) -> bool {
        self.queue.len() + self.carried.len() >= limits::PROMPT_QUEUE_COUNT
    }
}

/// Writes the carried prompts to the transcript, in their order, but for one that it holds already
/// (written while the pane waited for sign-in). It goes in the commit that carries them, after the
/// marker of the switch: they are what the new agent answers first.
pub(super) fn record(state: &mut State, generation: u32, changes: &mut Changes) -> Result<()> {
    for prompt in state.carried.clone() {
        early_rows::write(state, generation, &prompt, changes)?;
    }
    Ok(())
}

/// The event that says the queue waits for the person because a turn did not end with an answer.
pub(super) fn queue_held(pane: &str) -> (String, Value) {
    (
        event::PANE_QUEUE_PAUSED.into(),
        json!({"paneId":pane,"paused":true,"reason":"interrupted"}),
    )
}

/// Settles the carried prompts, if there are any, when the turn that got them ends as `reason`.
pub(super) fn settle(
    pane: &str,
    state: &mut State,
    reason: &TurnStopReason,
    now_ms: i64,
    changes: &mut Changes,
) -> Result<()> {
    let carried = std::mem::take(&mut state.carried);
    if carried.is_empty() {
        return Ok(());
    }
    let answered = match reason {
        TurnStopReason::EndTurn | TurnStopReason::MaxTokens | TurnStopReason::MaxTurnRequests => {
            true
        }
        TurnStopReason::Refusal | TurnStopReason::Cancelled | TurnStopReason::Error => false,
    };
    if answered {
        for prompt in &carried {
            state.early_rows.forget(&prompt.prompt_id);
        }
        return Ok(());
    }
    state.changed_queue()?;
    for prompt in carried.into_iter().rev() {
        state.queue.push_front(prompt);
    }
    state.prioritize_queue();
    if !state.queue_paused {
        state.queue_paused = true;
        changes.events.push(queue_held(pane));
    }
    changes
        .events
        .push(methods::queued(pane, state, now_ms, None)?);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_panes::ready_agent_state;
    use soyeht_protocol::PromptOrigin;

    fn enqueue(state: &mut State, text: &str, origin: PromptOrigin) -> String {
        state
            .enqueue(text.into(), origin, "now".into())
            .unwrap()
            .prompt_id
    }

    fn texts(state: &State) -> Vec<&str> {
        state.queue.iter().map(|p| p.text.as_str()).collect()
    }

    /// A pane whose first two messages went into the package, with one more message behind them.
    fn carrying() -> State {
        let mut state = ready_agent_state();
        let first = enqueue(&mut state, "first", PromptOrigin::Human);
        let second = enqueue(&mut state, "second", PromptOrigin::Human);
        enqueue(&mut state, "behind", PromptOrigin::Human);
        let written = state.queue[0].clone();
        early_rows::write(&mut state, 1, &written, &mut Changes::default()).unwrap();
        state.carry(&[first, second]).unwrap();
        assert_eq!(texts(&state), ["behind"]);
        state
    }

    fn end(state: &mut State, reason: TurnStopReason) -> Vec<String> {
        let mut changes = Changes::default();
        settle("pane", state, &reason, 0, &mut changes).unwrap();
        changes.events.into_iter().map(|(name, _)| name).collect()
    }

    #[test]
    fn a_turn_that_answered_the_package_has_answered_the_prompts_in_it() {
        for reason in [
            TurnStopReason::EndTurn,
            TurnStopReason::MaxTokens,
            TurnStopReason::MaxTurnRequests,
        ] {
            let mut state = carrying();
            assert!(end(&mut state, reason).is_empty());
            assert_eq!(texts(&state), ["behind"]);
            assert!(!state.queue_paused);
            assert!(state.carried.is_empty() && state.early_rows == Default::default());
        }
    }

    #[test]
    fn a_turn_that_did_not_answer_gives_the_prompts_back_in_order_and_holds_the_queue() {
        for reason in [
            TurnStopReason::Refusal,
            TurnStopReason::Cancelled,
            TurnStopReason::Error,
        ] {
            let mut state = carrying();
            let events = end(&mut state, reason);
            assert_eq!(events, [event::PANE_QUEUE_PAUSED, event::PANE_QUEUED]);
            assert_eq!(texts(&state), ["first", "second", "behind"]);
            assert!(state.queue_paused && state.carried.is_empty());
            // The transcript holds the first one already, and it still says so.
            assert!(state.early_rows.holds(&state.queue[0].prompt_id));
        }
    }

    #[test]
    fn the_transcript_gets_each_carried_prompt_that_it_does_not_hold_yet() {
        // The first was written while the pane waited for sign-in.
        let mut state = carrying();
        let mut changes = Changes::default();
        for _ in 0..2 {
            record(&mut state, 1, &mut changes).unwrap();
            let written: Vec<_> = changes.messages.iter().map(|m| m.text.as_str()).collect();
            assert_eq!(written, ["second"]);
            // A client takes a prompt that a row names out of its waiting list, and this one may
            // come back to it.
            assert!(changes.messages[0].prompt_id.is_none());
        }
    }

    #[test]
    fn a_queue_held_already_is_not_announced_as_held_again() {
        let mut state = carrying();
        state.queue_paused = true;
        assert_eq!(
            end(&mut state, TurnStopReason::Cancelled),
            [event::PANE_QUEUED]
        );
    }

    #[test]
    fn a_turn_that_carried_nothing_changes_nothing() {
        let mut state = ready_agent_state();
        enqueue(&mut state, "waiting", PromptOrigin::Human);
        let revision = state.queue_revision;
        assert!(end(&mut state, TurnStopReason::Error).is_empty());
        assert!(!state.queue_paused);
        assert_eq!(state.queue_revision, revision);
    }

    #[test]
    fn the_carried_prompts_keep_their_place_in_a_full_queue() {
        let mut state = carrying();
        while !state.queue_is_full() {
            enqueue(&mut state, "more", PromptOrigin::Human);
        }
        assert!(
            state
                .enqueue("one too many".into(), PromptOrigin::Human, "now".into())
                .is_err()
        );
        end(&mut state, TurnStopReason::Error);
        assert_eq!(state.queue.len(), limits::PROMPT_QUEUE_COUNT);
    }

    #[test]
    fn a_state_stored_before_prompts_were_carried_reads_as_carrying_none() {
        let mut stored = serde_json::to_value(carrying()).unwrap();
        assert_eq!(stored["carried"].as_array().unwrap().len(), 2);
        stored.as_object_mut().unwrap().remove("carried");
        let read: State = serde_json::from_value(stored).unwrap();
        assert!(read.carried.is_empty());
    }
}
