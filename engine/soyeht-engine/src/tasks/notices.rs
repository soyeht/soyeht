//! What a chief hears about the tasks of its workspace without asking for it: a task it did not
//! create by hand has ended, been blocked or gone back to the list, or its executor's turn stopped
//! for a limit. Events are noted when they are published, and the tick turns them into one prompt
//! per chief and, for a stopped turn, a comment on the task.

use super::events;
use crate::{
    agents::Changes,
    core::Core,
    errors::{self, Result},
    model,
    ports::StorePort,
};
use serde_json::{Value, json};
use soyeht_protocol::{
    BlockingKind, Comment, PaneMode, PromptOrigin, Role, Task, TaskState, TurnStopReason, event,
    limits,
};
use soyeht_store::database::Event;
use std::sync::{Mutex, PoisonError};
use uuid::Uuid;

/// The author of the comment the engine writes on a task.
const SYSTEM: &str = "system";
/// How much of a summary or a reason a chief's prompt repeats, in characters.
const SHOWN_CHARS: usize = limits::PROMPT_BYTES / 16;

/// The events a chief may need to hear of, between their publication and the next tick.
#[derive(Default)]
pub(crate) struct TaskNotices(Mutex<Vec<(String, Value)>>);

impl TaskNotices {
    /// Keeps the events of `events` that a chief hears of.
    pub(crate) fn note(&self, events: &[Event]) {
        let wanted = events
            .iter()
            .filter(|event| noteworthy(&event.method, &event.params))
            .map(|event| (event.method.clone(), event.params.clone()))
            .collect::<Vec<_>>();
        if !wanted.is_empty() {
            self.0
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .extend(wanted);
        }
    }

    fn take(&self) -> Vec<(String, Value)> {
        std::mem::take(&mut *self.0.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

fn state_of(value: &Value) -> Option<TaskState> {
    serde_json::from_value(value.clone()).ok()
}

fn stop_of(params: &Value) -> Option<TurnStopReason> {
    serde_json::from_value(params["stopReason"].clone()).ok()
}

fn noteworthy(method: &str, params: &Value) -> bool {
    match method {
        event::TASK_MOVED => matches!(
            (state_of(&params["from"]), state_of(&params["to"])),
            (_, Some(TaskState::Completed | TaskState::Cancelled))
                | (
                    Some(TaskState::InProgress | TaskState::InReview),
                    Some(TaskState::Todo)
                )
        ),
        event::TASK_BLOCKED => true,
        event::PANE_TURN_ENDED => limit_reached(stop_of(params)).is_some(),
        _ => false,
    }
}

/// What a turn that stopped for a limit or a refusal says went wrong; `None` for any other end.
fn limit_reached(reason: Option<TurnStopReason>) -> Option<&'static str> {
    match reason? {
        TurnStopReason::MaxTokens => Some("the model reached its output limit (max_tokens)"),
        TurnStopReason::MaxTurnRequests => {
            Some("the agent reached its limit of model requests in one turn (max_turn_requests)")
        }
        TurnStopReason::Refusal => Some("the model refused to continue (refusal)"),
        TurnStopReason::EndTurn | TurnStopReason::Cancelled | TurnStopReason::Error => None,
    }
}

fn shown(text: &str) -> String {
    let mut kept = text.chars().take(SHOWN_CHARS).collect::<String>();
    if kept.len() < text.len() {
        kept.push_str("...");
    }
    kept
}

impl Core {
    pub(crate) fn advance_task_notices(&mut self) -> Result<()> {
        for (method, params) in self.task_notices.take() {
            let result = match method.as_str() {
                event::PANE_TURN_ENDED => self.tell_of_stopped_turn(&params),
                _ => self.tell_of_task_change(&method, &params),
            };
            errors::log_if_failed("engine.task_notice_failed", result);
        }
        Ok(())
    }

    fn noticed_task(&self, params: &Value) -> Result<Option<Task>> {
        let (Some(workspace), Some(task)) =
            (params["workspaceId"].as_str(), params["taskId"].as_str())
        else {
            return Ok(None);
        };
        // A task a person made and dispatched by hand is the person's to follow.
        Ok(self
            .store
            .task(workspace, task)
            .map_err(errors::storage)?
            .filter(|task| task.created_by != "you"))
    }

    fn tell_of_task_change(&mut self, method: &str, params: &Value) -> Result<()> {
        let Some(task) = self.noticed_task(params)? else {
            return Ok(());
        };
        let name = format!("Task {} \"{}\"", task.task_id, shown(&task.title));
        let reason = shown(params["reason"].as_str().unwrap_or_default());
        let text = match method {
            event::TASK_BLOCKED => {
                let kind = serde_json::from_value::<BlockingKind>(params["kind"].clone())
                    .map(|kind| errors::wire_name(&kind))
                    .unwrap_or_else(|_| "blocked".into());
                format!("{name} is blocked ({kind}): {reason}")
            }
            _ => match state_of(&params["to"]) {
                Some(TaskState::Completed) => format!(
                    "{name} is completed. Summary: {}",
                    shown(task.summary.as_deref().unwrap_or("none given"))
                ),
                Some(TaskState::Cancelled) => format!("{name} was cancelled ({reason})"),
                _ => format!(
                    "{name} went back to the workspace list ({reason}): nobody holds it now"
                ),
            },
        };
        self.tell_chiefs(&task.workspace_id, &text)
    }

    fn tell_of_stopped_turn(&mut self, params: &Value) -> Result<()> {
        let Some(why) = limit_reached(stop_of(params)) else {
            return Ok(());
        };
        let Some(pane) = params["paneId"].as_str() else {
            return Ok(());
        };
        let Some(task) = self
            .store
            .active_task_for_pane(pane)
            .map_err(errors::storage)?
        else {
            return Ok(());
        };
        let text = format!(
            "The agent's turn on this task ended because {why}. The task has not moved: it is {} and the pane is idle.",
            errors::wire_name(&task.state)
        );
        let comment = Comment {
            comment_id: Uuid::new_v4().to_string(),
            task_id: task.task_id.clone(),
            author: SYSTEM.into(),
            text: text.clone(),
            at: self.timestamp(),
        };
        let workspace = task.workspace_id.clone();
        let mutation = StorePort::mutate(
            &mut self.store,
            "engine-task-notice",
            &Uuid::new_v4().to_string(),
            "task-stopped-turn",
            |change| {
                change.insert_comment(&workspace, &task.task_id, &comment)?;
                Ok((json!({}), vec![events::commented(&task, &comment)]))
            },
        )
        .map_err(errors::storage)?;
        self.publish(&mutation.events)?;
        if task.created_by != "you" {
            let line = format!("Task {} \"{}\": {text}", task.task_id, shown(&task.title));
            self.tell_chiefs(&workspace, &line)?;
        }
        Ok(())
    }

    /// One prompt, from the engine, in each open chief pane of the workspace.
    fn tell_chiefs(&mut self, workspace: &str, text: &str) -> Result<()> {
        let chiefs = self
            .panes
            .iter()
            .filter(|(id, pane)| {
                let stored = &pane.stored;
                !stored.closed
                    && stored.pane.workspace_id == workspace
                    && stored.pane.mode == PaneMode::Agent
                    && self
                        .agents
                        .get(id.as_str())
                        .is_some_and(|agent| agent.state.mcp_role == Role::Chief)
            })
            .map(|(id, _)| id.clone())
            .collect::<Vec<_>>();
        for chief in chiefs {
            let mut state = self.agent_state(&chief)?;
            if state.harness_switch.is_some() {
                continue;
            }
            let prompt = state.enqueue(
                format!("Update from the workspace: {text}"),
                PromptOrigin::Automatic,
                self.timestamp(),
            )?;
            let saved = self.pane(&chief)?.stored.clone();
            let events = vec![model::pane_queued(
                &chief,
                state.queue.len(),
                vec![prompt.prompt_id],
                false,
            )?];
            self.commit_agent(
                saved,
                state,
                Changes {
                    events,
                    ..Changes::default()
                },
                None,
                json!({}),
            )?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn moved(from: &str, to: &str) -> Value {
        json!({"from": from, "to": to})
    }

    #[test]
    fn a_chief_hears_of_an_end_a_block_a_release_and_a_limit_and_of_nothing_else() {
        for (from, to) in [
            ("in_review", "completed"),
            ("in_progress", "cancelled"),
            ("in_progress", "todo"),
            ("in_review", "todo"),
        ] {
            assert!(
                noteworthy(event::TASK_MOVED, &moved(from, to)),
                "{from} {to}"
            );
        }
        for (from, to) in [
            ("todo", "in_progress"),
            ("in_progress", "in_review"),
            ("in_review", "in_progress"),
        ] {
            assert!(
                !noteworthy(event::TASK_MOVED, &moved(from, to)),
                "{from} {to}"
            );
        }
        assert!(noteworthy(event::TASK_BLOCKED, &json!({})));
        for reason in ["max_tokens", "max_turn_requests", "refusal"] {
            assert!(noteworthy(
                event::PANE_TURN_ENDED,
                &json!({"stopReason": reason})
            ));
        }
        for reason in ["end_turn", "cancelled", "error"] {
            assert!(!noteworthy(
                event::PANE_TURN_ENDED,
                &json!({"stopReason": reason})
            ));
        }
        assert!(!noteworthy(event::TASK_COMMENTED, &json!({})));
    }

    #[test]
    fn a_long_reason_is_cut_and_a_short_one_is_whole() {
        assert_eq!(shown("short"), "short");
        let cut = shown(&"é".repeat(2 * SHOWN_CHARS));
        assert_eq!(cut.chars().count(), SHOWN_CHARS + 3);
        assert!(cut.ends_with("..."));
    }
}
