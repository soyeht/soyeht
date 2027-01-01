//! The replica of a workspace's tasks: the board, the detail of each task opened, and what needs
//! the person's attention.

use crate::Event;
use crate::state::{Effect, State};
use serde_json::Value;
use soyeht_protocol::{
    AttentionChangedEvent, AttentionItem, EventName, Task, TaskCommentedEvent, TaskCreatedEvent,
    TaskMovedEvent, TaskPhraseChangedEvent, TaskShowResult, TaskSubitemChangedEvent,
};
use std::collections::{HashMap, HashSet};

/// Cached task details and tasks whose in-flight detail was overtaken by an event.
#[derive(Default)]
pub(crate) struct TaskDetails {
    entries: HashMap<(String, String), TaskShowResult>,
    overtaken: HashSet<(String, String)>,
}

impl TaskDetails {
    pub(crate) fn retain(
        &mut self,
        keep: impl FnMut(&(String, String), &mut TaskShowResult) -> bool,
    ) {
        self.entries.retain(keep);
    }
}

/// What the engine told the client about a task, to apply to the replica.
#[derive(Debug, Clone, PartialEq)]
pub enum TaskUpdate {
    /// The tasks of one workspace, read in pages: what was told meanwhile can be newer.
    Listed(Vec<Task>),
    /// One task with its subitems, comments, attempts and history.
    Detail(Box<TaskShowResult>),
    /// A task a request the person made created or dispatched.
    Changed(Task),
    /// A task a request the person made moved: read again, as the engine may have changed more.
    Moved(Task),
}

impl State {
    pub fn tasks_in<'a>(&'a self, workspace_id: &'a str) -> impl Iterator<Item = &'a Task> {
        self.tasks
            .iter()
            .filter(move |task| task.workspace_id == workspace_id)
    }

    /// A task of a workspace. Task ids are numbered inside a workspace (`WS-1`), so two
    /// workspaces have tasks with the same id: the key is the pair.
    pub fn task(&self, workspace_id: &str, task_id: &str) -> Option<&Task> {
        self.tasks
            .iter()
            .find(|task| task.workspace_id == workspace_id && task.task_id == task_id)
    }

    pub fn task_detail(&self, workspace_id: &str, task_id: &str) -> Option<&TaskShowResult> {
        self.task_details
            .entries
            .get(&task_key(workspace_id, task_id))
    }

    pub fn attention_in(&self, workspace_id: &str) -> &[AttentionItem] {
        self.attention.get(workspace_id).map_or(&[], Vec::as_slice)
    }

    /// The tasks and the attention items a snapshot lists. Attention belongs to the workspace of
    /// the pane it is about.
    pub(crate) fn adopt_tasks(&mut self, tasks: &[Value], attention: &[Value]) {
        match decode_all::<Task>(tasks) {
            Ok(items) => self.tasks = items,
            Err(error) => self.report(
                crate::state::problem::kind::TASKS_UNREADABLE,
                format!("The tasks could not be read ({error})."),
            ),
        }
        self.task_details.entries.clear();
        self.task_details.overtaken.clear();
        self.attention.clear();
        match decode_all::<AttentionItem>(attention) {
            Ok(items) => {
                for item in items {
                    let workspace = self
                        .panes
                        .iter()
                        .find(|pane| pane.pane_id == item.pane_id)
                        .map(|pane| pane.workspace_id.clone());
                    if let Some(workspace) = workspace {
                        self.attention.entry(workspace).or_default().push(item);
                    }
                }
            }
            Err(error) => {
                self.report(
                    crate::state::problem::kind::ATTENTION_UNREADABLE,
                    format!("What needs you could not be read ({error})."),
                );
            }
        }
    }

    /// Why the last load of the task's detail failed, if it did.
    pub fn task_load_failure(&self, workspace_id: &str, task_id: &str) -> Option<&str> {
        self.pending
            .task_load_failures
            .get(&task_key(workspace_id, task_id))
            .map(String::as_str)
    }

    /// The task's detail arrived, or is asked for again.
    pub fn forget_task_load_failure(&mut self, workspace_id: &str, task_id: &str) {
        self.pending
            .task_load_failures
            .remove(&task_key(workspace_id, task_id));
    }

    /// What the engine said about a task: its update, the pane of the task opened, or a refused
    /// load or move.
    pub(crate) fn task_event(&mut self, event: Event) -> Vec<Effect> {
        match event {
            Event::Task(update) => self.apply_task_update(update),
            Event::TaskLoadFailed {
                workspace_id,
                task_id,
                reason,
            } => {
                self.pending
                    .task_load_failures
                    .insert(task_key(&workspace_id, &task_id), reason);
                Vec::new()
            }
            Event::TaskMoveFailed {
                workspace_id,
                task_id,
            } => {
                self.race_cancel_failed(&workspace_id, &task_id);
                Vec::new()
            }
            Event::TaskPane {
                task,
                ticket,
                pane_id,
            } => {
                self.upsert_task(task);
                match pane_id {
                    Some(pane_id) => self.opened(ticket, pane_id),
                    None => {
                        self.expected.retain(|expected| expected.ticket != ticket);
                        Vec::new()
                    }
                }
            }
            _ => Vec::new(),
        }
    }

    pub(crate) fn apply_task_update(&mut self, update: TaskUpdate) -> Vec<Effect> {
        match update {
            TaskUpdate::Listed(tasks) => {
                // The engine never deletes a task, so one that the list lacks is a new one.
                for task in tasks {
                    self.upsert_task(task);
                }
                Vec::new()
            }
            TaskUpdate::Detail(detail) => {
                let key = task_key(&detail.task.workspace_id, &detail.task.task_id);
                self.forget_task_load_failure(&key.0, &key.1);
                if self.task_details.overtaken.remove(&key)
                    || !self.replace_task(detail.task.clone())
                {
                    return self.reload_task(key.0, key.1);
                }
                self.task_details.entries.insert(key, *detail);
                Vec::new()
            }
            TaskUpdate::Changed(task) => {
                self.upsert_task(task);
                Vec::new()
            }
            TaskUpdate::Moved(task) => {
                let reload = Effect::LoadTask {
                    workspace_id: task.workspace_id.clone(),
                    task_id: task.task_id.clone(),
                };
                let mut effects = self.race_closes(&task);
                self.upsert_task(task);
                effects.insert(0, reload);
                effects
            }
        }
    }

    /// A task replaces the one with its key and goes to the end, as on the Mac, unless the
    /// replica already holds a newer version.
    pub(crate) fn upsert_task(&mut self, task: Task) {
        self.replace_task(task);
    }

    fn replace_task(&mut self, task: Task) -> bool {
        if self
            .task(&task.workspace_id, &task.task_id)
            .is_some_and(|known| task.version < known.version)
        {
            return false;
        }
        self.tasks.retain(|known| {
            known.workspace_id != task.workspace_id || known.task_id != task.task_id
        });
        if let Some(detail) = self
            .task_details
            .entries
            .get_mut(&task_key(&task.workspace_id, &task.task_id))
        {
            detail.task = task.clone();
        }
        self.tasks.push(task);
        true
    }

    pub(crate) fn task_notification(
        &mut self,
        name: EventName,
        params: Value,
    ) -> serde_json::Result<Vec<Effect>> {
        Ok(match name {
            EventName::TaskCreated => {
                self.upsert_task(serde_json::from_value::<TaskCreatedEvent>(params)?.task);
                Vec::new()
            }
            EventName::TaskPhraseChanged => {
                let event = serde_json::from_value::<TaskPhraseChangedEvent>(params)?;
                self.change_task(&event.workspace_id, &event.task_id, |task| {
                    task.phrase = event.phrase.clone()
                });
                Vec::new()
            }
            EventName::TaskCommented => {
                let event = serde_json::from_value::<TaskCommentedEvent>(params)?;
                let key = task_key(&event.workspace_id, &event.task_id);
                if let Some(detail) = self.task_details.entries.get_mut(&key) {
                    detail
                        .comments
                        .retain(|known| known.comment_id != event.comment.comment_id);
                    detail.comments.push(event.comment);
                }
                self.task_details.overtaken.insert(key);
                Vec::new()
            }
            EventName::TaskSubitemChanged => {
                let event = serde_json::from_value::<TaskSubitemChangedEvent>(params)?;
                let key = task_key(&event.workspace_id, &event.task_id);
                if let Some(detail) = self.task_details.entries.get_mut(&key) {
                    detail
                        .subitems
                        .retain(|known| known.subitem_id != event.subitem.subitem_id);
                    detail.subitems.push(event.subitem);
                }
                self.task_details.overtaken.insert(key);
                Vec::new()
            }
            // What changed in a task is told by the task itself: read it again.
            EventName::TaskMoved => {
                let event = serde_json::from_value::<TaskMovedEvent>(params)?;
                self.reload_task(event.workspace_id, event.task_id)
            }
            EventName::TaskClaimed
            | EventName::TaskReleased
            | EventName::TaskBlocked
            | EventName::TaskUnblocked
            | EventName::TaskUpdated => {
                let reference = (
                    params.get("workspaceId").and_then(Value::as_str),
                    params.get("taskId").and_then(Value::as_str),
                );
                match reference {
                    (Some(workspace), Some(task)) => {
                        self.reload_task(workspace.to_owned(), task.to_owned())
                    }
                    _ => Vec::new(),
                }
            }
            EventName::AttentionChanged => {
                let event = serde_json::from_value::<AttentionChangedEvent>(params)?;
                self.attention.insert(event.workspace_id, event.items);
                Vec::new()
            }
            _ => Vec::new(),
        })
    }

    fn reload_task(&self, workspace_id: String, task_id: String) -> Vec<Effect> {
        if self.connection == crate::state::Connection::Connected {
            vec![Effect::LoadTask {
                workspace_id,
                task_id,
            }]
        } else {
            Vec::new()
        }
    }

    fn change_task(&mut self, workspace_id: &str, task_id: &str, change: impl Fn(&mut Task)) {
        if let Some(task) = self
            .tasks
            .iter_mut()
            .find(|task| task.workspace_id == workspace_id && task.task_id == task_id)
        {
            change(task);
            let task = task.clone();
            let key = task_key(workspace_id, task_id);
            if let Some(detail) = self.task_details.entries.get_mut(&key) {
                detail.task = task;
            }
        }
    }
}

/// The key of a task in the replica: its workspace and its id.
fn task_key(workspace_id: &str, task_id: &str) -> (String, String) {
    (workspace_id.to_owned(), task_id.to_owned())
}

fn decode_all<T: serde::de::DeserializeOwned>(items: &[Value]) -> serde_json::Result<Vec<T>> {
    items
        .iter()
        .map(|item| serde_json::from_value(item.clone()))
        .collect()
}

#[cfg(test)]
mod tests {
    use crate::{
        Event, Snapshot,
        state::{Effect, State},
        tasks::TaskUpdate,
        testing::{event, pane, workspace},
    };
    use serde_json::{Value, json};
    use soyeht_protocol::EventName;

    fn task(id: &str, state: &str, phrase: &str) -> Value {
        json!({"workspaceId": "w", "taskId": id, "title": id, "description": "d", "mustNotChange": "m",
               "state": state, "priority": "medium", "dependencies": [], "currentAttempt": 0,
               "prContract": false, "createdAt": "2026-10-09T20:00:00Z", "createdBy": "you",
               "version": 1, "phrase": phrase})
    }

    fn connected() -> State {
        let mut state = State::default();
        state.apply(Event::Connected(Snapshot {
            panes: vec![pane("a", "w", "agent")],
            workspaces: vec![workspace("w")],
            tasks: vec![task("WS-1", "todo", "free"), task("WS-2", "todo", "free")],
            attention: vec![
                json!({"attentionId": "x1", "paneId": "a", "message": "Needs an answer", "createdAt": "now"}),
                json!({"attentionId": "x2", "paneId": "gone", "message": "Lost", "createdAt": "now"}),
            ],
            ..Snapshot::default()
        }));
        state
    }

    fn ids(state: &State) -> Vec<&str> {
        state
            .tasks_in("w")
            .map(|task| task.task_id.as_str())
            .collect()
    }

    #[test]
    fn a_snapshot_brings_the_tasks_and_what_needs_the_person_by_workspace() {
        let state = connected();
        assert_eq!(ids(&state), ["WS-1", "WS-2"]);
        assert_eq!(state.attention_in("w").len(), 1);
        assert!(state.attention_in("other").is_empty() && state.problem.is_none());
    }

    #[test]
    fn a_task_that_changes_goes_to_the_end_and_its_phrase_follows_events() {
        let mut state = connected();
        state.apply(event(
            EventName::TaskCreated,
            json!({"task": task("WS-3", "todo", "new")}),
        ));
        state.apply(event(
            EventName::TaskCreated,
            json!({"task": task("WS-1", "in_progress", "busy")}),
        ));
        assert_eq!(ids(&state), ["WS-2", "WS-3", "WS-1"]);
        state.apply(event(
            EventName::TaskPhraseChanged,
            json!({"workspaceId": "w", "taskId": "WS-2", "phrase": "waiting"}),
        ));
        assert_eq!(state.task("w", "WS-2").unwrap().phrase, "waiting");
    }

    fn reload(id: &str) -> Effect {
        Effect::LoadTask {
            workspace_id: "w".into(),
            task_id: id.into(),
        }
    }

    #[test]
    fn what_an_event_does_not_carry_is_read_again_from_the_engine() {
        let mut state = connected();
        let moved = state.apply(event(
            EventName::TaskMoved,
            json!({"workspaceId": "w", "taskId": "WS-1", "actor": "a", "from": "todo", "to": "in_progress", "reason": "r"}),
        ));
        assert_eq!(moved, [reload("WS-1")]);
        let blocked = state.apply(event(
            EventName::TaskBlocked,
            json!({"workspaceId": "w", "taskId": "WS-2"}),
        ));
        assert_eq!(blocked, [reload("WS-2")]);
        let moved_by_me = state.apply(Event::Task(TaskUpdate::Moved(
            serde_json::from_value(task("WS-1", "in_review", "ci")).unwrap(),
        )));
        assert_eq!(moved_by_me, [reload("WS-1")]);
        state.apply(Event::Disconnected("gone".into()));
        let offline = state.apply(event(
            EventName::TaskUpdated,
            json!({"workspaceId": "w", "taskId": "WS-1", "version": 2}),
        ));
        assert!(offline.is_empty());
    }

    #[test]
    fn a_detail_keeps_its_comments_and_subitems_as_events_change_them() {
        let mut state = connected();
        let detail = json!({"task": task("WS-1", "todo", "free"), "subitems": [], "comments": [],
                            "attempts": [], "history": []});
        state.apply(Event::Task(TaskUpdate::Detail(Box::new(
            serde_json::from_value(detail).unwrap(),
        ))));
        let comment = |text: &str| {
            json!({"workspaceId": "w", "taskId": "WS-1", "comment": {"commentId": "c1", "taskId": "WS-1",
                   "author": "you", "text": text, "at": "now"}})
        };
        state.apply(event(EventName::TaskCommented, comment("first")));
        state.apply(event(EventName::TaskCommented, comment("edited")));
        let held = state.task_detail("w", "WS-1").unwrap();
        assert_eq!(held.comments.len(), 1);
        assert_eq!(held.comments[0].text, "edited");
        state.apply(event(
            EventName::TaskSubitemChanged,
            json!({"workspaceId": "w", "taskId": "WS-1", "subitem": {"subitemId": "s1", "taskId": "WS-1",
                   "text": "step", "state": "done"}}),
        ));
        assert_eq!(state.task_detail("w", "WS-1").unwrap().subitems.len(), 1);
        state.apply(event(
            EventName::AttentionChanged,
            json!({"workspaceId": "w", "count": 0, "items": []}),
        ));
        assert!(state.attention_in("w").is_empty());
    }

    #[test]
    fn a_dispatch_settles_the_pane_it_opened_and_a_list_keeps_what_it_lacks() {
        let mut state = connected();
        state.expect_open(7, "w");
        let dispatched: soyeht_protocol::Task =
            serde_json::from_value(task("WS-1", "in_progress", "started")).unwrap();
        let effects = state.apply(Event::TaskPane {
            task: dispatched,
            ticket: 7,
            pane_id: Some("a".into()),
        });
        assert_eq!(effects, [Effect::FocusPane("a".into())]);
        state.apply(Event::Task(TaskUpdate::Listed(vec![
            serde_json::from_value(task("WS-9", "todo", "x")).unwrap(),
        ])));
        assert_eq!(ids(&state), ["WS-2", "WS-1", "WS-9"]);
        state.apply(Event::Task(TaskUpdate::Listed(vec![
            serde_json::from_value(versioned("WS-9", "completed", "later", 3)).unwrap(),
            serde_json::from_value(versioned("WS-9", "todo", "older", 2)).unwrap(),
        ])));
        assert_eq!(state.task("w", "WS-9").unwrap().phrase, "later");
    }

    /// The same task number in another workspace, as the engine numbers them per workspace.
    fn elsewhere(id: &str, state: &str, phrase: &str) -> soyeht_protocol::Task {
        let mut other = task(id, state, phrase);
        other["workspaceId"] = json!("v");
        serde_json::from_value(other).unwrap()
    }

    fn versioned(id: &str, state: &str, phrase: &str, version: u64) -> Value {
        let mut value = task(id, state, phrase);
        value["version"] = json!(version);
        value
    }

    fn detail_update(task: Value) -> Event {
        let detail = json!({"task": task, "subitems": [], "comments": [], "attempts": [],
                            "history": []});
        Event::Task(TaskUpdate::Detail(Box::new(
            serde_json::from_value(detail).unwrap(),
        )))
    }

    #[test]
    fn an_older_task_version_does_not_overwrite_a_newer_one() {
        let mut state = connected();
        state.apply(detail_update(versioned("WS-1", "cancelled", "stopped", 3)));
        state.expect_open(9, "w");
        state.apply(Event::TaskPane {
            task: serde_json::from_value(versioned("WS-1", "in_progress", "stale", 1)).unwrap(),
            ticket: 9,
            pane_id: Some("a".into()),
        });
        state.apply(Event::Task(TaskUpdate::Changed(
            serde_json::from_value(versioned("WS-1", "todo", "older", 2)).unwrap(),
        )));
        state.apply(detail_update(versioned("WS-1", "todo", "older-detail", 2)));
        assert_eq!(state.task("w", "WS-1").unwrap().version, 3);
        assert_eq!(state.task("w", "WS-1").unwrap().phrase, "stopped");
        assert_eq!(state.task_detail("w", "WS-1").unwrap().task.version, 3);
        state.apply(Event::Task(TaskUpdate::Changed(
            serde_json::from_value(versioned("WS-1", "todo", "reopened", 4)).unwrap(),
        )));
        assert_eq!(state.task("w", "WS-1").unwrap().version, 4);
        assert_eq!(
            state.task_detail("w", "WS-1").unwrap().task.phrase,
            "reopened"
        );
    }

    #[test]
    fn held_details_follow_the_list_of_a_workspace_and_a_snapshot() {
        let mut state = connected();
        let mut other = task("WS-1", "todo", "theirs");
        other["workspaceId"] = json!("v");
        state.apply(detail_update(task("WS-1", "todo", "free")));
        state.apply(detail_update(task("WS-2", "todo", "free")));
        state.apply(detail_update(other));
        state.apply(Event::Task(TaskUpdate::Listed(vec![
            serde_json::from_value(versioned("WS-1", "in_progress", "updated", 2)).unwrap(),
        ])));
        assert_eq!(
            state.task_detail("w", "WS-1").unwrap().task.phrase,
            "updated"
        );
        assert!(state.task_detail("v", "WS-1").is_some());
        state.apply(Event::Disconnected("gone".into()));
        state.apply(Event::Connected(Snapshot {
            workspaces: vec![workspace("w")],
            tasks: vec![versioned("WS-1", "in_review", "after", 3)],
            ..Snapshot::default()
        }));
        assert_eq!(state.task("w", "WS-1").unwrap().phrase, "after");
        assert!(state.task_detail("w", "WS-1").is_none());
        assert!(state.task_detail("w", "WS-2").is_none());
        assert!(state.task_detail("v", "WS-1").is_none());
    }

    #[test]
    fn a_stale_detail_version_reloads_instead_of_staying_missing() {
        let mut state = connected();
        state.apply(Event::Task(TaskUpdate::Listed(vec![
            serde_json::from_value(versioned("WS-1", "in_progress", "v2", 2)).unwrap(),
        ])));
        let effects = state.apply(detail_update(task("WS-1", "todo", "v1")));
        assert_eq!(effects, [reload("WS-1")]);
        assert!(state.task_detail("w", "WS-1").is_none());
        assert!(
            state
                .apply(detail_update(versioned("WS-1", "in_progress", "v2", 2)))
                .is_empty()
        );
        assert_eq!(state.task_detail("w", "WS-1").unwrap().task.version, 2);
    }

    #[test]
    fn a_detail_overtaken_by_comment_or_subitem_reloads_without_overwriting() {
        let mut state = connected();
        let comment = |id: &str, cid: &str, text: &str| {
            json!({"workspaceId": "w", "taskId": id, "comment": {
                "commentId": cid, "taskId": id, "author": "you", "text": text, "at": "now"
            }})
        };
        let subitem = |id: &str, sid: &str, done: &str| {
            json!({"workspaceId": "w", "taskId": id, "subitem": {
                "subitemId": sid, "taskId": id, "text": "step", "state": done
            }})
        };
        // First open: a comment arrives before the initial detail reply.
        state.apply(event(
            EventName::TaskCommented,
            comment("WS-1", "c1", "early"),
        ));
        assert_eq!(
            state.apply(detail_update(task("WS-1", "todo", "free"))),
            [reload("WS-1")]
        );
        assert!(state.task_detail("w", "WS-1").is_none());
        let with_comment = json!({
            "task": task("WS-1", "todo", "free"),
            "subitems": [],
            "comments": [{"commentId": "c1", "taskId": "WS-1", "author": "you",
                          "text": "early", "at": "now"}],
            "attempts": [],
            "history": []
        });
        assert!(
            state
                .apply(Event::Task(TaskUpdate::Detail(Box::new(
                    serde_json::from_value(with_comment).unwrap(),
                ))))
                .is_empty()
        );
        assert_eq!(state.task_detail("w", "WS-1").unwrap().comments.len(), 1);
        // Cached detail: a subitem update arrives before a same-version detail reply.
        state.apply(event(
            EventName::TaskSubitemChanged,
            subitem("WS-1", "s1", "done"),
        ));
        assert_eq!(
            state.apply(detail_update(task("WS-1", "todo", "free"))),
            [reload("WS-1")]
        );
        assert_eq!(state.task_detail("w", "WS-1").unwrap().subitems.len(), 1);
        assert_eq!(state.task_detail("w", "WS-1").unwrap().comments.len(), 1);
        // Cached detail: a comment arrives before a same-version detail reply.
        state.apply(detail_update(task("WS-2", "todo", "free")));
        state.apply(event(
            EventName::TaskCommented,
            comment("WS-2", "c2", "kept"),
        ));
        assert_eq!(
            state.apply(detail_update(task("WS-2", "todo", "free"))),
            [reload("WS-2")]
        );
        assert_eq!(state.task_detail("w", "WS-2").unwrap().comments.len(), 1);
        assert!(
            state
                .apply(detail_update(task("WS-2", "todo", "free")))
                .is_empty()
        );
    }

    #[test]
    fn tasks_of_two_workspaces_with_the_same_number_are_two_tasks() {
        let mut state = connected();
        state.apply(Event::Task(TaskUpdate::Changed(elsewhere(
            "WS-1",
            "in_progress",
            "theirs",
        ))));
        assert_eq!(ids(&state), ["WS-1", "WS-2"], "w keeps its WS-1");
        assert_eq!(state.task("w", "WS-1").unwrap().phrase, "free");
        assert_eq!(state.task("v", "WS-1").unwrap().phrase, "theirs");
        assert!(state.task("x", "WS-1").is_none());
        // An event about one of them moves only that one.
        state.apply(event(
            EventName::TaskPhraseChanged,
            json!({"workspaceId": "v", "taskId": "WS-1", "phrase": "later"}),
        ));
        assert_eq!(state.task("w", "WS-1").unwrap().phrase, "free");
        assert_eq!(state.task("v", "WS-1").unwrap().phrase, "later");
    }

    #[test]
    fn the_detail_of_a_task_belongs_to_its_workspace() {
        let mut state = connected();
        state.apply(Event::Task(TaskUpdate::Changed(elsewhere(
            "WS-1", "todo", "theirs",
        ))));
        let detail = |workspace: &str, phrase: &str| {
            let mut task = task("WS-1", "todo", phrase);
            task["workspaceId"] = json!(workspace);
            json!({"task": task, "subitems": [], "comments": [], "attempts": [], "history": []})
        };
        for (workspace, phrase) in [("w", "free"), ("v", "theirs")] {
            state.apply(Event::Task(TaskUpdate::Detail(Box::new(
                serde_json::from_value(detail(workspace, phrase)).unwrap(),
            ))));
        }
        assert_eq!(state.task_detail("w", "WS-1").unwrap().task.phrase, "free");
        assert_eq!(
            state.task_detail("v", "WS-1").unwrap().task.phrase,
            "theirs"
        );
        assert!(state.task_detail("x", "WS-1").is_none());
    }
}
