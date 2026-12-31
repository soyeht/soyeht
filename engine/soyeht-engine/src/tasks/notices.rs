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
use std::{
    collections::{BTreeMap, VecDeque},
    sync::{Mutex, PoisonError},
};
use uuid::Uuid;

/// The author of the comment the engine writes on a task.
const SYSTEM: &str = "system";

/// Undelivered notices kept in memory per chief pane before the oldest is dropped.
const MAX_WAITING_PER_CHIEF: usize = 64;

/// An event a chief may need to hear of.
enum Notice {
    Moved(TaskMovedEvent),
    Blocked(TaskBlockedEvent),
    TurnEnded(PaneTurnEndedEvent),
}

/// A chief's pane and the workspace it hears of.
type Listener = (String, String);

/// The notices between the publication of their events and the next tick, notices waiting for a
/// busy or switching chief, and the streak of the failures to deliver them.
pub(crate) struct TaskNotices {
    held: Mutex<Vec<Notice>>,
    waiting: Mutex<BTreeMap<Listener, VecDeque<String>>>,
    failures: Mutex<Streak>,
}

impl Default for TaskNotices {
    fn default() -> Self {
        Self {
            held: Mutex::default(),
            waiting: Mutex::default(),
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

    fn defer(&self, chief: &Listener, prompt: String) {
        let mut waiting = self.waiting.lock().unwrap_or_else(PoisonError::into_inner);
        let queue = waiting.entry(chief.clone()).or_default();
        while queue.len() >= MAX_WAITING_PER_CHIEF {
            queue.pop_front();
        }
        queue.push_back(prompt);
    }

    fn waiting_chiefs(&self) -> Vec<Listener> {
        let waiting = self.waiting.lock().unwrap_or_else(PoisonError::into_inner);
        waiting.keys().cloned().collect()
    }

    /// Takes the notices that wait for `chief`, oldest first.
    fn take_waiting(&self, chief: &Listener) -> VecDeque<String> {
        let mut waiting = self.waiting.lock().unwrap_or_else(PoisonError::into_inner);
        waiting.remove(chief).unwrap_or_default()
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
    deliver_waiting(core);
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

fn is_open_chief(core: &Core, (id, workspace): &Listener) -> bool {
    core.panes.get(id).is_some_and(|pane| {
        !pane.stored.closed
            && pane.stored.pane.workspace_id == *workspace
            && pane.stored.pane.mode == PaneMode::Agent
            && core
                .agents
                .get(id)
                .is_some_and(|agent| agent.state.mcp_role == Role::Chief)
    })
}

/// Tells each chief what waited for it, as far as its queue has room. What waited for a pane that
/// is no longer a chief of that workspace is dropped.
fn deliver_waiting(core: &mut Core) {
    for chief in core.task_notices().waiting_chiefs() {
        let waited = core.task_notices().take_waiting(&chief);
        if !is_open_chief(core, &chief) {
            continue;
        }
        for prompt in waited {
            let told = tell(core, &chief, prompt);
            core.task_notices().settle(told);
        }
    }
}

/// Queues `prompt` in the pane of `chief`, or keeps it for later while the pane cannot take it.
fn tell(core: &mut Core, chief: &Listener, prompt: String) -> Result<()> {
    let id = &chief.0;
    let mut state = core.agent_state(id)?;
    if state.harness_switch.is_some() || state.queue_is_full() {
        core.task_notices().defer(chief, prompt);
        return Ok(());
    }
    state.enqueue(prompt, PromptOrigin::Automatic, core.timestamp())?;
    let saved = core.pane(id)?.stored.clone();
    let events = vec![crate::agents::methods::queued(
        id,
        &state,
        core.now_ms(),
        None,
    )?];
    let changes = Changes {
        events,
        ..Changes::default()
    };
    core.commit_agent(saved, state, changes, None, json!({}))?;
    Ok(())
}

/// One prompt, from the engine, in each open chief pane of the workspace that `skip` (given the
/// pane's id and name) does not name.
fn tell_chiefs(
    core: &mut Core,
    workspace: &str,
    text: &str,
    skip: impl Fn(&str, &str) -> bool,
) -> Result<()> {
    let prompt = format!("Update from the workspace: {text}");
    let chiefs = core
        .panes
        .iter()
        .filter(|(id, pane)| !skip(id, &pane.stored.pane.name))
        .map(|(id, _)| (id.clone(), workspace.to_owned()))
        .filter(|chief| is_open_chief(core, chief))
        .collect::<Vec<_>>();
    let mut told = Ok(());
    for chief in chiefs {
        // One chief that cannot be told keeps none of the others from hearing.
        told = told.and(tell(core, &chief, prompt.clone()));
    }
    told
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

    fn listener(id: &str) -> Listener {
        (id.into(), "w".into())
    }

    fn waits(core: &Core, id: &str) -> bool {
        core.task_notices().waiting_chiefs().contains(&listener(id))
    }

    fn seed_chief(core: &mut Core, directory: &std::path::Path, id: &str) {
        crate::test_panes::insert_agent_pane(core, directory, id, "w");
        core.agents.get_mut(id).unwrap().state.mcp_role = Role::Chief;
    }

    fn seed_agent_task(core: &mut Core) {
        let mut task = crate::tasks::rules::tests::task_fixture(TaskState::Completed);
        task.workspace_id = "w".into();
        task.task_id = "WS-1".into();
        task.created_by = "chief".into();
        task.owner_pane_id = None;
        StorePort::mutate(&mut core.store, "test", "seed", "seed-task", |change| {
            change.insert_task(&task)?;
            Ok((json!({}), Vec::new()))
        })
        .unwrap();
    }

    fn note_completed(core: &Core) {
        core.task_notices().note(&[Event {
            id: 1,
            method: event::TASK_MOVED.into(),
            params: moved("in_review", "completed"),
        }]);
    }

    #[test]
    fn switching_and_full_chiefs_hear_later_others_hear_now_and_closed_chiefs_drop() {
        let (mut core, directory) = crate::test_panes::core_with_workspace("w");
        for id in ["chief-a", "chief-b", "chief-c", "chief-d"] {
            seed_chief(&mut core, &directory, id);
        }
        seed_agent_task(&mut core);
        core.agents.get_mut("chief-a").unwrap().state.harness_switch =
            Some(crate::agents::switching::tests::checkpoint(false));
        let full = &mut core.agents.get_mut("chief-b").unwrap().state;
        for n in 0..soyeht_protocol::limits::PROMPT_QUEUE_COUNT {
            full.enqueue(format!("wait {n}"), PromptOrigin::Human, "now".into())
                .unwrap();
        }
        core.agents.get_mut("chief-d").unwrap().state.harness_switch =
            Some(crate::agents::switching::tests::checkpoint(false));

        note_completed(&core);
        advance(&mut core).unwrap();

        assert_eq!(core.agents.agent("chief-c").state.queue.len(), 1);
        assert!(core.agents.agent("chief-a").state.queue.is_empty());
        assert!(waits(&core, "chief-a"));
        assert!(waits(&core, "chief-b"));
        assert!(waits(&core, "chief-d"));

        // Bounding: extra notices while full drop the oldest and stay within the cap.
        for _ in 0..=MAX_WAITING_PER_CHIEF {
            core.task_notices()
                .defer(&listener("chief-d"), "extra".into());
        }
        assert_eq!(
            core.task_notices().waiting.lock().unwrap()[&listener("chief-d")].len(),
            MAX_WAITING_PER_CHIEF
        );

        // chief-a finishes switching, chief-b frees a slot, chief-d closes.
        core.agents.get_mut("chief-a").unwrap().state.harness_switch = None;
        let first = core.agents.agent("chief-b").state.queue[0]
            .prompt_id
            .clone();
        core.agents
            .get_mut("chief-b")
            .unwrap()
            .state
            .remove(&first)
            .unwrap();
        core.panes.get_mut("chief-d").unwrap().stored.closed = true;

        advance(&mut core).unwrap();

        assert_eq!(core.agents.agent("chief-a").state.queue.len(), 1);
        assert!(
            core.agents
                .agent("chief-b")
                .state
                .queue
                .iter()
                .any(|item| item.text.contains("Task WS-1 is completed"))
        );
        assert!(core.task_notices().waiting_chiefs().is_empty());
        crate::test_paths::remove_after(core, directory);
    }

    #[test]
    fn updating_dependencies_of_an_active_task_enters_attention_and_notifies_the_chief() {
        let (mut core, directory) = crate::test_panes::core_with_workspace("w");
        seed_chief(&mut core, &directory, "chief-1");
        crate::test_panes::insert_agent_pane(&mut core, &directory, "pane-1", "w");
        let (conn, _rx) = crate::test_panes::human_client(&mut core);
        core.clients.get_mut(&conn).unwrap().scope = "local:test".into();
        let mut active = crate::tasks::rules::tests::task_fixture(TaskState::InProgress);
        active.workspace_id = "w".into();
        active.task_id = "WS-1".into();
        active.created_by = "chief-1".into();
        active.owner_pane_id = Some("pane-1".into());
        let mut dep = crate::tasks::rules::tests::task_fixture(TaskState::Todo);
        dep.workspace_id = "w".into();
        dep.task_id = "WS-2".into();
        dep.owner_pane_id = None;
        StorePort::mutate(&mut core.store, "test", "seed-dep", "seed", |change| {
            change.insert_task(&active)?;
            change.insert_task(&dep)?;
            change.schedule_task_retry("w", "WS-1", 1_000)?;
            Ok((json!({}), Vec::new()))
        })
        .unwrap();

        let raw = json!({
            "workspaceId": "w",
            "taskId": "WS-1",
            "version": active.version,
            "dependencies": ["WS-2"],
            "idempotencyKey": "upd-dep-1"
        });
        core.task_author(&conn, soyeht_protocol::method::TASK_UPDATE, &raw)
            .unwrap();
        advance(&mut core).unwrap();

        let attention = soyeht_store::agents::attention(&core.store, "w").unwrap();
        assert_eq!(attention.len(), 1);
        assert_eq!(
            attention[0].attention_id,
            crate::tasks::blocking::attention_id("WS-1")
        );
        assert!(core.store.due_task_retries(i64::MAX).unwrap().is_empty());
        assert!(core.agents.agent("chief-1").state.queue.iter().any(|item| {
            item.text
                .contains("Task WS-1 is blocked (missing_information)")
        }));
        crate::test_paths::remove_after(core, directory);
    }
}
