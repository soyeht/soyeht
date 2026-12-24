//! What a chief hears about the tasks of its workspace without asking for it: a task it did not
//! create by hand has ended, been blocked or gone back to the list, or its executor's turn stopped
//! for a limit. Events are noted when they are published, and the tick turns them into one prompt
//! per chief and, for a stopped turn, a comment on the task.

use super::events;
use crate::streak::Streak;
use crate::{
    agents::Changes,
    core::Core,
    errors::{self, Result},
    ports::StorePort,
};
use serde_json::json;
use soyeht_platform::log;
use soyeht_protocol::{
    Comment, PaneMode, PaneTurnEndedEvent, PromptOrigin, Role, Task, TaskBlockedEvent,
    TaskMovedEvent, TaskState, TurnStopReason, event,
};
use soyeht_store::database::Event;
use std::sync::{Mutex, PoisonError};
use uuid::Uuid;

/// The author of the comment the engine writes on a task.
const SYSTEM: &str = "system";

/// An event a chief may need to hear of.
enum Notice {
    Moved(TaskMovedEvent),
    Blocked(TaskBlockedEvent),
    TurnEnded(PaneTurnEndedEvent),
}

/// The notices between the publication of their events and the next tick, and the streak of
/// the failures to deliver them.
pub(crate) struct TaskNotices {
    held: Mutex<Vec<Notice>>,
    failures: Mutex<Streak>,
}

impl Default for TaskNotices {
    fn default() -> Self {
        Self {
            held: Mutex::default(),
            failures: Mutex::new(Streak::once()),
        }
    }
}

impl TaskNotices {
    /// Keeps the events of `events` that a chief hears of.
    pub(crate) fn note(&self, events: &[Event]) {
        let wanted = events.iter().filter_map(notice).collect::<Vec<_>>();
        if !wanted.is_empty() {
            self.held
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .extend(wanted);
        }
    }

    fn take(&self) -> Vec<Notice> {
        std::mem::take(&mut *self.held.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// Logs a failure to deliver a notice at its first and at each change of kind, and the
    /// recovery once.
    fn settle(&self, result: Result<()>) {
        let mut failures = self.failures.lock().unwrap_or_else(PoisonError::into_inner);
        match result {
            Ok(()) => {
                if let Some(attempts) = failures.succeed() {
                    log::event(
                        "engine.task_notice_recovered",
                        &[("failures", &attempts.to_string())],
                    );
                }
            }
            Err(error) => {
                if failures.fail(&errors::wire_name(&errors::kind(&error))) {
                    log::failure("engine.task_notice_failed", &error);
                }
            }
        }
    }
}

/// The notice an event is, when a chief hears of it. An event that does not read as its own type
/// is not noted: the contract checks every event the engine publishes.
fn notice(event: &Event) -> Option<Notice> {
    match event.method.as_str() {
        event::TASK_MOVED => match serde_json::from_value::<TaskMovedEvent>(event.params.clone()) {
            Ok(moved) if ends_or_returns(&moved) => Some(Notice::Moved(moved)),
            _ => None,
        },
        event::TASK_BLOCKED => match serde_json::from_value(event.params.clone()) {
            Ok(blocked) => Some(Notice::Blocked(blocked)),
            _ => None,
        },
        event::PANE_TURN_ENDED => {
            match serde_json::from_value::<PaneTurnEndedEvent>(event.params.clone()) {
                Ok(ended) if limit_reached(&ended.stop_reason).is_some() => {
                    Some(Notice::TurnEnded(ended))
                }
                _ => None,
            }
        }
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

/// Tells the chiefs what the notices noted since the last tick say. A notice carries facts the
/// engine knows (the task, its state, the kind of a block, the limit a turn reached) and none of
/// the words an executor wrote: a chief reads those with `task_show`, as what they are, text
/// from another agent.
pub(crate) fn advance(core: &mut Core) -> Result<()> {
    for notice in core.task_notices().take() {
        let result = match notice {
            Notice::Moved(moved) => {
                let text = match moved.to {
                    TaskState::Completed => "is completed".to_owned(),
                    TaskState::Cancelled => "was cancelled".to_owned(),
                    _ => "went back to the workspace list, and nobody holds it now".to_owned(),
                };
                task_changed(
                    core,
                    &moved.workspace_id,
                    &moved.task_id,
                    &text,
                    Doer::Name(&moved.actor),
                )
            }
            Notice::Blocked(blocked) => {
                let text = format!("is blocked ({})", errors::wire_name(&blocked.kind));
                let doer = blocked
                    .actor
                    .as_ref()
                    .and_then(|actor| actor.pane_id.as_deref());
                task_changed(
                    core,
                    &blocked.workspace_id,
                    &blocked.task_id,
                    &text,
                    Doer::Pane(doer),
                )
            }
            Notice::TurnEnded(ended) => stopped_turn(core, &ended),
        };
        core.task_notices().settle(result);
    }
    Ok(())
}

/// Who did what a notice tells, so a chief is not told of its own action.
enum Doer<'a> {
    /// The name the pane carries (the actor of a move).
    Name(&'a str),
    Pane(Option<&'a str>),
}

/// Tells the chiefs of a task an agent created what happened to it.
fn task_changed(
    core: &mut Core,
    workspace: &str,
    task: &str,
    what: &str,
    doer: Doer<'_>,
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
    let text = format!(
        "Task {} {what} (state {}). Read the task with task_show for what its executor wrote.",
        task.task_id,
        errors::wire_name(&task.state)
    );
    tell_chiefs(core, workspace, &text, |id, name| match doer {
        Doer::Name(actor) => name == actor,
        Doer::Pane(pane) => pane == Some(id),
    })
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
    comment(core, &task, &text)?;
    if task.created_by != "you" {
        let line = format!("Task {}: {text}", task.task_id);
        tell_chiefs(core, &task.workspace_id, &line, |id, _| id == ended.pane_id)?;
    }
    Ok(())
}

/// Writes a comment of the engine's own on `task`.
pub(super) fn comment(core: &mut Core, task: &Task, text: &str) -> Result<()> {
    let comment = Comment {
        comment_id: Uuid::new_v4().to_string(),
        task_id: task.task_id.clone(),
        author: SYSTEM.into(),
        text: text.into(),
        at: core.timestamp(),
    };
    let mutation = StorePort::mutate(
        &mut core.store,
        "engine-task-notice",
        &Uuid::new_v4().to_string(),
        "task-comment",
        |change| {
            change.insert_comment(&task.workspace_id, &task.task_id, &comment)?;
            Ok((json!({}), vec![events::commented(task, &comment)]))
        },
    )
    .map_err(errors::storage)?;
    core.publish(&mutation.events)
}

/// One prompt, from the engine, in each open chief pane of the workspace that `skip` (given the
/// pane's id and name) does not name.
fn tell_chiefs(
    core: &mut Core,
    workspace: &str,
    text: &str,
    skip: impl Fn(&str, &str) -> bool,
) -> Result<()> {
    let chiefs = core
        .panes
        .iter()
        .filter(|(id, pane)| {
            let stored = &pane.stored;
            !stored.closed
                && stored.pane.workspace_id == workspace
                && stored.pane.mode == PaneMode::Agent
                && !skip(id, &stored.pane.name)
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
        state.enqueue(
            format!("Update from the workspace: {text}"),
            PromptOrigin::Automatic,
            core.timestamp(),
        )?;
        let saved = core.pane(&chief)?.stored.clone();
        let events = vec![crate::agents::methods::queued(
            &chief,
            &state,
            core.now_ms(),
            None,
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
    fn a_notice_queued_behind_a_draft_says_the_draft_holds_the_queue() {
        let (mut core, directory) = crate::test_panes::core_with_workspace("w");
        crate::test_panes::insert_agent_pane(&mut core, &directory, "chief", "w");
        let state = &mut core.agents.get_mut("chief").unwrap().state;
        state.mcp_role = Role::Chief;
        state.draft_until_ms = i64::MAX;

        tell_chiefs(&mut core, "w", "a task moved", |_, _| false).unwrap();

        let events = core.store.replay(0).unwrap().1;
        let queued = events
            .iter()
            .find(|found| found.method == soyeht_protocol::event::PANE_QUEUED)
            .unwrap();
        assert_eq!(queued.params["draft"], true);
        assert_eq!(queued.params["n"], 1);
        crate::test_paths::remove_after(core, directory);
    }
}
