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
use serde_json::json;
use soyeht_protocol::{
    Comment, PaneMode, PaneTurnEndedEvent, PromptOrigin, Role, Task, TaskBlockedEvent,
    TaskMovedEvent, TaskState, TurnStopReason, event, limits,
};
use soyeht_store::database::Event;
use std::sync::{Mutex, PoisonError};
use uuid::Uuid;

/// The author of the comment the engine writes on a task.
const SYSTEM: &str = "system";
/// How much of a summary or a reason a chief's prompt repeats, in characters.
const SHOWN_CHARS: usize = limits::PROMPT_BYTES / 16;

/// An event a chief may need to hear of.
enum Notice {
    Moved(TaskMovedEvent),
    Blocked(TaskBlockedEvent),
    TurnEnded(PaneTurnEndedEvent),
}

/// The notices between the publication of their events and the next tick.
#[derive(Default)]
pub(crate) struct TaskNotices(Mutex<Vec<Notice>>);

impl TaskNotices {
    /// Keeps the events of `events` that a chief hears of.
    pub(crate) fn note(&self, events: &[Event]) {
        let wanted = events.iter().filter_map(notice).collect::<Vec<_>>();
        if !wanted.is_empty() {
            self.0
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .extend(wanted);
        }
    }

    fn take(&self) -> Vec<Notice> {
        std::mem::take(&mut *self.0.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

/// The notice an event is, when a chief hears of it. An event that does not read as its own type
/// is not noted: the contract checks every event the engine publishes.
fn notice(event: &Event) -> Option<Notice> {
    let params = event.params.clone();
    match event.method.as_str() {
        event::TASK_MOVED => match serde_json::from_value::<TaskMovedEvent>(params) {
            Ok(moved) if ends_or_returns(&moved) => Some(Notice::Moved(moved)),
            _ => None,
        },
        event::TASK_BLOCKED => match serde_json::from_value(params) {
            Ok(blocked) => Some(Notice::Blocked(blocked)),
            _ => None,
        },
        event::PANE_TURN_ENDED => match serde_json::from_value::<PaneTurnEndedEvent>(params) {
            Ok(ended) if limit_reached(&ended.stop_reason).is_some() => {
                Some(Notice::TurnEnded(ended))
            }
            _ => None,
        },
        _ => None,
    }
}

fn ends_or_returns(moved: &TaskMovedEvent) -> bool {
    matches!(
        (&moved.from, &moved.to),
        (_, TaskState::Completed | TaskState::Cancelled)
            | (TaskState::InProgress | TaskState::InReview, TaskState::Todo)
    )
}

/// What a turn that stopped for a limit or a refusal says went wrong; `None` for any other end.
fn limit_reached(reason: &TurnStopReason) -> Option<&'static str> {
    match reason {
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

/// Tells the chiefs what the notices noted since the last tick say.
pub(crate) fn advance(core: &mut Core) -> Result<()> {
    for notice in core.task_notices().take() {
        let result = match notice {
            Notice::Moved(moved) => task_changed(
                core,
                &moved.workspace_id,
                &moved.task_id,
                |task| match moved.to {
                    TaskState::Completed => format!(
                        "{} is completed. Summary: {}",
                        name(task),
                        shown(task.summary.as_deref().unwrap_or("none given"))
                    ),
                    TaskState::Cancelled => {
                        format!("{} was cancelled ({})", name(task), shown(&moved.reason))
                    }
                    _ => format!(
                        "{} went back to the workspace list ({}): nobody holds it now",
                        name(task),
                        shown(&moved.reason)
                    ),
                },
            ),
            Notice::Blocked(blocked) => {
                task_changed(core, &blocked.workspace_id, &blocked.task_id, |task| {
                    format!(
                        "{} is blocked ({}): {}",
                        name(task),
                        errors::wire_name(&blocked.kind),
                        shown(&blocked.reason)
                    )
                })
            }
            Notice::TurnEnded(ended) => stopped_turn(core, &ended),
        };
        errors::log_if_failed("engine.task_notice_failed", result);
    }
    Ok(())
}

fn name(task: &Task) -> String {
    format!("Task {} \"{}\"", task.task_id, shown(&task.title))
}

/// Tells the chiefs of a task an agent created what happened to it, in the words of `text`.
fn task_changed(
    core: &mut Core,
    workspace: &str,
    task: &str,
    text: impl FnOnce(&Task) -> String,
) -> Result<()> {
    // A task a person made and dispatched by hand is the person's to follow.
    let Some(task) = core
        .store
        .task(workspace, task)
        .map_err(errors::storage)?
        .filter(|task| task.created_by != "you")
    else {
        return Ok(());
    };
    tell_chiefs(core, workspace, &text(&task))
}

/// The turn of a pane ended for a limit: its task gets a comment and its chiefs hear of it.
fn stopped_turn(core: &mut Core, ended: &PaneTurnEndedEvent) -> Result<()> {
    let Some(why) = limit_reached(&ended.stop_reason) else {
        return Ok(());
    };
    let Some(task) = core
        .store
        .active_task_for_pane(&ended.pane_id)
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
        at: core.timestamp(),
    };
    let workspace = task.workspace_id.clone();
    let mutation = StorePort::mutate(
        &mut core.store,
        "engine-task-notice",
        &Uuid::new_v4().to_string(),
        "task-stopped-turn",
        |change| {
            change.insert_comment(&workspace, &task.task_id, &comment)?;
            Ok((json!({}), vec![events::commented(&task, &comment)]))
        },
    )
    .map_err(errors::storage)?;
    core.publish(&mutation.events)?;
    if task.created_by != "you" {
        tell_chiefs(core, &workspace, &format!("{}: {text}", name(&task)))?;
    }
    Ok(())
}

/// One prompt, from the engine, in each open chief pane of the workspace.
fn tell_chiefs(core: &mut Core, workspace: &str, text: &str) -> Result<()> {
    let chiefs = core
        .panes
        .iter()
        .filter(|(id, pane)| {
            let stored = &pane.stored;
            !stored.closed
                && stored.pane.workspace_id == workspace
                && stored.pane.mode == PaneMode::Agent
                && core
                    .agents
                    .get(id.as_str())
                    .is_some_and(|agent| agent.state.mcp_role == Role::Chief)
        })
        .map(|(id, _)| id.clone())
        .collect::<Vec<_>>();
    for chief in chiefs {
        let mut state = core.agent_state(&chief)?;
        if state.harness_switch.is_some() {
            continue;
        }
        let prompt = state.enqueue(
            format!("Update from the workspace: {text}"),
            PromptOrigin::Automatic,
            core.timestamp(),
        )?;
        let saved = core.pane(&chief)?.stored.clone();
        let events = vec![model::pane_queued(
            &chief,
            state.queue.len(),
            vec![prompt.prompt_id],
            false,
        )?];
        core.commit_agent(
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

#[cfg(test)]
mod tests {
    use super::*;

    fn envelope(mut params: serde_json::Value) -> serde_json::Value {
        params["eventId"] = json!("1");
        params["at"] = json!("2026-12-10T00:00:00Z");
        params
    }

    fn moved(from: &str, to: &str) -> serde_json::Value {
        envelope(
            json!({"workspaceId":"w","taskId":"WS-1","actor":"you","from":from,"to":to,"reason":"r"}),
        )
    }

    fn blocked() -> serde_json::Value {
        envelope(
            json!({"workspaceId":"w","taskId":"WS-1","kind":"missing_information","reason":"r"}),
        )
    }

    fn ended(reason: &str) -> serde_json::Value {
        envelope(json!({"paneId":"p","promptId":"q","stopReason":reason}))
    }

    /// Whether a chief hears of the event a task or a pane published.
    fn noted(method: &str, params: serde_json::Value) -> bool {
        notice(&Event {
            id: 1,
            method: method.into(),
            params,
        })
        .is_some()
    }

    #[test]
    fn a_chief_hears_of_an_end_a_block_a_release_and_a_limit_and_of_nothing_else() {
        for (from, to) in [
            ("in_review", "completed"),
            ("in_progress", "cancelled"),
            ("in_progress", "todo"),
            ("in_review", "todo"),
        ] {
            assert!(noted(event::TASK_MOVED, moved(from, to)), "{from} {to}");
        }
        for (from, to) in [
            ("todo", "in_progress"),
            ("in_progress", "in_review"),
            ("in_review", "in_progress"),
        ] {
            assert!(!noted(event::TASK_MOVED, moved(from, to)), "{from} {to}");
        }
        assert!(noted(event::TASK_BLOCKED, blocked()));
        for reason in ["max_tokens", "max_turn_requests", "refusal"] {
            assert!(noted(event::PANE_TURN_ENDED, ended(reason)), "{reason}");
        }
        for reason in ["end_turn", "cancelled", "error"] {
            assert!(!noted(event::PANE_TURN_ENDED, ended(reason)), "{reason}");
        }
        assert!(!noted(event::TASK_COMMENTED, json!({})));
    }

    #[test]
    fn a_long_reason_is_cut_and_a_short_one_is_whole() {
        assert_eq!(shown("short"), "short");
        let cut = shown(&"é".repeat(2 * SHOWN_CHARS));
        assert_eq!(cut.chars().count(), SHOWN_CHARS + 3);
        assert!(cut.ends_with("..."));
    }
}
