//! How a tool call that was running when its turn was cancelled ends (contract 04,
//! `session/cancel`). An adapter may report the command it has just interrupted as completed, so
//! while a cancel is pending a call keeps the status it had and the reported one is set aside until
//! the turn says how it ended: cancelled, so was the call; run to its end by an agent that dropped
//! the cancel, the reported status stands.

use super::state::State;
use soyeht_protocol::{ToolCall, ToolStatus};

/// Applies the rule to an adapter's report of the call kept under `key`, which was `before` until
/// this report.
pub(super) fn reported(state: &mut State, key: &str, before: ToolStatus, tool: &mut ToolCall) {
    if state.cancel_at_ms.is_some() && !before.is_finished() && tool.status.is_finished() {
        let outcome = std::mem::replace(&mut tool.status, before);
        state.held_tool_outcomes.insert(key.into(), outcome);
    }
}

/// Gives the call kept under `key` its last status as its turn closes it; `cancelled` says the
/// turn was cancelled.
pub(super) fn close(state: &mut State, key: &str, cancelled: bool, tool: &mut ToolCall) {
    let held = state.held_tool_outcomes.remove(key);
    if cancelled && (held.is_some() || !tool.status.is_finished()) {
        tool.status = ToolStatus::Cancelled;
    } else if let Some(outcome) = held {
        tool.status = outcome;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agents::state::tests::state;

    fn command(status: ToolStatus) -> ToolCall {
        ToolCall {
            tool_call_id: "t".into(),
            title: "sleep 60".into(),
            kind: Some("execute".into()),
            status,
            content: None,
            locations: Vec::new(),
            raw_input: None,
            raw_output: None,
        }
    }

    #[test]
    fn a_report_of_the_end_waits_for_the_turn_while_a_cancel_is_pending() {
        let mut state = state();
        state.cancel_at_ms = Some(1);
        let mut tool = command(ToolStatus::Completed);
        reported(&mut state, "tool:t", ToolStatus::InProgress, &mut tool);
        assert_eq!(tool.status, ToolStatus::InProgress);
        close(&mut state, "tool:t", true, &mut tool);
        assert_eq!(tool.status, ToolStatus::Cancelled);
        assert!(state.held_tool_outcomes.is_empty());
    }

    #[test]
    fn a_call_that_ended_before_the_cancel_keeps_its_status() {
        let mut state = state();
        state.cancel_at_ms = Some(1);
        let mut tool = command(ToolStatus::Failed);
        reported(&mut state, "tool:t", ToolStatus::Failed, &mut tool);
        close(&mut state, "tool:t", true, &mut tool);
        assert_eq!(tool.status, ToolStatus::Failed);
    }

    #[test]
    fn without_a_cancel_nothing_is_held_and_an_open_call_stays_as_reported() {
        let mut state = state();
        let mut tool = command(ToolStatus::Completed);
        reported(&mut state, "tool:t", ToolStatus::InProgress, &mut tool);
        assert_eq!(tool.status, ToolStatus::Completed);
        let mut open = command(ToolStatus::InProgress);
        close(&mut state, "tool:o", false, &mut open);
        assert_eq!(open.status, ToolStatus::InProgress);
    }
}
