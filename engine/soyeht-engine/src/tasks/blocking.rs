use super::{PhraseFacts, events, is_ended, next_version, phrase, poll_once};
use crate::{
    agents::{Changes, state::State},
    core::Core,
    errors::{self, Result},
    ports::StorePort,
};
use serde_json::{Value, json};
use soyeht_protocol::{
    Attempt, AttemptResult, AttentionItem, Blocking, BlockingKind, Comment, PaneState,
    PromptOrigin, Task, TaskMove, TaskState, limits,
};
use soyeht_store::database::{Change, Result as StoreResult};
use uuid::Uuid;

pub(crate) const RETRY_DELAY_MS: i64 = limits::TASK_EXTERNAL_RETRY_DELAY_SEC as i64 * 1000;

#[derive(Debug, PartialEq)]
enum BlockingAction {
    None,
    DependencyCompleted(Task),
    DependencyCancelled(Task),
    DependencyReopened(Task),
    Retry(Task),
    NeedsInformation(Task),
}

pub(crate) struct TaskBlockingChange {
    expected_version: u32,
    task: Task,
    attempt: Option<Attempt>,
    movement: Option<TaskMove>,
    comment: Option<Comment>,
    next_retry_ms: Option<i64>,
}

impl TaskBlockingChange {
    pub(crate) fn persist(&self, change: &Change<'_>) -> StoreResult<()> {
        change.replace_task(&self.task, self.expected_version)?;
        if let Some(attempt) = &self.attempt {
            change.replace_attempt(&self.task.workspace_id, &self.task.task_id, attempt)?;
        }
        if let Some(movement) = &self.movement {
            change.insert_move(&self.task.workspace_id, &self.task.task_id, movement)?;
        }
        if let Some(comment) = &self.comment {
            change.insert_comment(&self.task.workspace_id, &self.task.task_id, comment)?;
        }
        if let Some(due) = self.next_retry_ms {
            change.schedule_task_retry(&self.task.workspace_id, &self.task.task_id, due)
        } else {
            change.clear_task_retry(&self.task.workspace_id, &self.task.task_id)
        }
    }

    fn events(&self) -> Vec<(String, Value)> {
        let task = &self.task;
        let mut emitted = events::revised(task, true);
        if let Some(movement) = &self.movement {
            emitted.push(events::moved(task, movement));
        }
        if let Some(comment) = &self.comment {
            emitted.push(events::commented(task, comment));
        }
        emitted
    }
}

fn with_blocking_reason(task: &Task, reason: String) -> Result<Task> {
    let mut updated = task.clone();
    let blocking = errors::invariant(
        updated.blocking.as_mut(),
        "Blocked task lost its blocking value",
    )?;
    blocking.reason = reason;
    updated.version = next_version(task)?;
    updated.phrase = phrase(&updated, &PhraseFacts::default());
    Ok(updated)
}

fn dependency_action(task: &Task, dependency: &Task) -> Result<BlockingAction> {
    if is_ended(&task.state) {
        return Ok(BlockingAction::None);
    }
    let cancelled_reason = task
        .blocking
        .as_ref()
        .is_some_and(|blocking| blocking.reason == "dependency cancelled");
    match &dependency.state {
        TaskState::Completed => {
            let mut updated = task.clone();
            updated.blocking = None;
            updated.state = TaskState::Todo;
            updated.owner_pane_id = None;
            // The task is free to be claimed again, so it is no part of the race it was in
            // (ADR 0185, decision 5).
            updated.race_id = None;
            updated.review_badge = None;
            updated.version = next_version(task)?;
            updated.phrase = phrase(&updated, &PhraseFacts::default());
            Ok(BlockingAction::DependencyCompleted(updated))
        }
        TaskState::Cancelled if !cancelled_reason => Ok(BlockingAction::DependencyCancelled(
            with_blocking_reason(task, "dependency cancelled".into())?,
        )),
        state if !is_ended(state) && cancelled_reason => {
            let reason = format!("waiting for {}", dependency.task_id);
            Ok(BlockingAction::DependencyReopened(with_blocking_reason(
                task, reason,
            )?))
        }
        _ => Ok(BlockingAction::None),
    }
}

fn external_action(task: &Task, owner_alive: bool) -> Result<BlockingAction> {
    if is_ended(&task.state) {
        return Ok(BlockingAction::None);
    }
    let blocking = errors::invariant(
        task.blocking.as_ref(),
        "Scheduled task lost its blocking value",
    )?;
    if blocking.kind != BlockingKind::ExternalError {
        return Ok(BlockingAction::None);
    }
    let count = blocking.retry_count.unwrap_or(0);
    let mut updated = task.clone();
    if owner_alive && count < limits::TASK_EXTERNAL_RETRIES as u32 {
        let value = errors::invariant(
            updated.blocking.as_mut(),
            "Scheduled task lost its blocking value",
        )?;
        value.retry_count = Some(count + 1);
        updated.version = next_version(task)?;
        return Ok(BlockingAction::Retry(updated));
    }
    updated.blocking = Some(Blocking {
        kind: BlockingKind::MissingInformation,
        reason: blocking.reason.clone(),
        dependency_task_id: None,
        retry_count: None,
    });
    updated.version = next_version(task)?;
    updated.phrase = phrase(&updated, &PhraseFacts::default());
    Ok(BlockingAction::NeedsInformation(updated))
}

pub(crate) fn attention_id(task_id: &str) -> String {
    format!("task:{task_id}:blocking")
}

pub(crate) fn attention(task: &Task, pane: &str, timestamp: String) -> AttentionItem {
    AttentionItem {
        attention_id: attention_id(&task.task_id),
        pane_id: pane.into(),
        request_id: None,
        message: format!("{}: {}", task.task_id, task.phrase),
        created_at: timestamp,
    }
}

pub(crate) fn matching_attention(
    store: &soyeht_store::database::Store,
    workspace: &str,
    ids: &[&str],
) -> Result<Vec<AttentionItem>> {
    Ok(soyeht_store::agents::attention(store, workspace)
        .map_err(errors::storage)?
        .into_iter()
        .filter(|item| ids.contains(&item.attention_id.as_str()))
        .collect())
}

pub(crate) fn clear_attention_id(
    change: &Change<'_>,
    workspace: &str,
    attention_id: &str,
) -> StoreResult<Option<(String, Value)>> {
    let items: Vec<_> = soyeht_store::agents::attention_in_change(change, workspace)?
        .into_iter()
        .filter(|item| item.attention_id == attention_id)
        .collect();
    remove_attention(change, workspace, &items)
}

pub(crate) fn clear_blocking_attention(
    change: &Change<'_>,
    workspace: &str,
    task_id: &str,
) -> StoreResult<Option<(String, Value)>> {
    clear_attention_id(change, workspace, &attention_id(task_id))
}

pub(crate) fn remove_attention(
    change: &Change<'_>,
    workspace: &str,
    items: &[AttentionItem],
) -> StoreResult<Option<(String, Value)>> {
    if items.is_empty() {
        return Ok(None);
    }
    for item in items {
        change.remove_attention(&item.pane_id, &item.attention_id)?;
    }
    let remaining = soyeht_store::agents::attention_in_change(change, workspace)?;
    Ok(Some(crate::model::attention_changed(workspace, &remaining)))
}

impl Core {
    pub(crate) fn advance_task_blocking(&mut self) -> Result<()> {
        self.advance_dependency_blocks()?;
        let due = self
            .store
            .due_task_retries(self.now_ms())
            .map_err(errors::storage)?;
        for task in due {
            self.advance_external_block(task)?;
        }
        Ok(())
    }

    fn advance_dependency_blocks(&mut self) -> Result<()> {
        // A dependency block ends only when a task row changes.
        poll_once(self, "dependency_blocks", |core| {
            core.advance_dependency_rows()?;
            Ok(true)
        })
    }

    /// The dependency blocks whose dependency has closed. A block that cannot end yet waits for the
    /// write that changes its dependency, which the change counter reports.
    fn advance_dependency_rows(&mut self) -> Result<()> {
        let blocked = self.store.blocked_tasks().map_err(errors::storage)?;
        for task in blocked {
            if is_ended(&task.state) {
                continue;
            }
            let Some(blocking) = task.blocking.as_ref() else {
                continue;
            };
            if blocking.kind != BlockingKind::Dependency {
                continue;
            }
            let dependency_id = errors::invariant(
                blocking.dependency_task_id.as_deref(),
                "Dependency block has no task id",
            )?;
            let dependency = self
                .store
                .task(&task.workspace_id, dependency_id)
                .map_err(errors::storage)?
                .ok_or_else(|| errors::internal("Dependency task disappeared"))?;
            match dependency_action(&task, &dependency)? {
                BlockingAction::DependencyCompleted(updated) => {
                    self.finish_dependency_block(task, updated)?;
                }
                BlockingAction::DependencyCancelled(updated) => {
                    self.persist_block_change(task, updated, None, true)?;
                }
                BlockingAction::DependencyReopened(updated) => {
                    self.persist_block_change(task, updated, None, false)?;
                }
                _ => {}
            }
        }
        Ok(())
    }

    fn finish_dependency_block(&mut self, task: Task, updated: Task) -> Result<()> {
        let at = self.timestamp();
        let mut attempt = task
            .owner_pane_id
            .as_ref()
            .map(|_| self.open_attempt(&task))
            .transpose()?;
        if let Some(value) = &mut attempt {
            value.end = Some(at.clone());
            value.result = Some(AttemptResult::Returned);
            value.summary = Some("dependency completed".into());
        }
        let movement = (task.state != TaskState::Todo).then(|| TaskMove {
            actor: "system".into(),
            from: task.state.clone(),
            to: TaskState::Todo,
            reason: "dependency completed".into(),
            at: at.clone(),
        });
        let comment = task.owner_pane_id.as_ref().map(|_| Comment {
            comment_id: Uuid::new_v4().to_string(),
            task_id: task.task_id.clone(),
            author: "system".into(),
            text: "dependency completed; task returned".into(),
            at,
        });
        let change = TaskBlockingChange {
            expected_version: task.version,
            task: updated,
            attempt,
            movement,
            comment,
            next_retry_ms: None,
        };
        self.commit_block_change(task.owner_pane_id.as_deref(), change, None, None)
    }

    fn advance_external_block(&mut self, task: Task) -> Result<()> {
        if !is_retryable_external_block(&task) {
            return self.update_block_retry(&task, None);
        }
        let owner = task.owner_pane_id.clone();
        let owner_alive = owner.as_deref().is_some_and(|pane| {
            self.panes.get(pane).is_some_and(|running| {
                !running.stored.closed && running.stored.pane.state != PaneState::Dead
            }) && self.agents.has(pane)
        });
        match external_action(&task, owner_alive)? {
            BlockingAction::Retry(updated) => self.retry_external_block(task, updated),
            BlockingAction::NeedsInformation(updated) => {
                self.persist_block_change(task, updated, None, true)
            }
            _ => Ok(()),
        }
    }

    fn retry_external_block(&mut self, current: Task, updated: Task) -> Result<()> {
        let pane = errors::invariant(
            current.owner_pane_id.as_deref(),
            "Retryable task has no executor",
        )?;
        let mut state = self.agent_state(pane)?;
        if state.queue_is_full() {
            return self
                .update_block_retry(&current, Some(self.now_ms().saturating_add(RETRY_DELAY_MS)));
        }
        let blocking = errors::invariant(
            current.blocking.as_ref(),
            "Retryable task lost its blocking value",
        )?;
        let prompt = state.enqueue_identified(
            format!(
                "{}retry:{}",
                super::feedback::prompt_prefix(&current.task_id),
                Uuid::new_v4()
            ),
            format!(
                "Retry the task after this external error: {}",
                blocking.reason
            ),
            PromptOrigin::Automatic,
            self.timestamp(),
        )?;
        let change = TaskBlockingChange {
            expected_version: current.version,
            task: updated,
            attempt: None,
            movement: None,
            comment: None,
            next_retry_ms: None,
        };
        self.commit_block_change(Some(pane), change, Some((state, prompt.prompt_id)), None)
    }

    fn update_block_retry(&mut self, task: &Task, due: Option<i64>) -> Result<()> {
        let workspace = task.workspace_id.clone();
        let task_id = task.task_id.clone();
        let action = if due.is_some() {
            "task.block.retry_deferred"
        } else {
            "task.block.retry_cleared"
        };
        StorePort::mutate(
            &mut self.store,
            "engine-task",
            &Uuid::new_v4().to_string(),
            action,
            |change| {
                if let Some(due) = due {
                    change.schedule_task_retry(&workspace, &task_id, due)?;
                } else {
                    change.clear_task_retry(&workspace, &task_id)?;
                }
                Ok((json!({}), Vec::new()))
            },
        )
        .map_err(errors::storage)?;
        Ok(())
    }

    fn persist_block_change(
        &mut self,
        current: Task,
        updated: Task,
        next_retry_ms: Option<i64>,
        needs_attention: bool,
    ) -> Result<()> {
        let owner = current.owner_pane_id.clone();
        let change = TaskBlockingChange {
            expected_version: current.version,
            task: updated,
            attempt: None,
            movement: None,
            comment: None,
            next_retry_ms,
        };
        self.commit_block_change(
            owner.as_deref(),
            change,
            None,
            needs_attention.then_some(()),
        )
    }

    fn commit_block_change(
        &mut self,
        pane: Option<&str>,
        change: TaskBlockingChange,
        queued: Option<(State, String)>,
        needs_attention: Option<()>,
    ) -> Result<()> {
        if let Some(pane) = pane
            && self.agents.has(pane)
            && self
                .panes
                .get(pane)
                .is_some_and(|value| !value.stored.closed)
        {
            return self.commit_block_for_agent(pane, change, queued, needs_attention);
        }
        self.commit_block_without_agent(change, needs_attention.is_some())
    }

    fn commit_block_for_agent(
        &mut self,
        pane: &str,
        change: TaskBlockingChange,
        queued: Option<(State, String)>,
        needs_attention: Option<()>,
    ) -> Result<()> {
        let task_for_attention = change.task.clone();
        let attention_id = attention_id(&change.task.task_id);
        let state = queued
            .as_ref()
            .map_or_else(|| self.agent_state(pane), |(state, _)| Ok(state.clone()))?;
        let saved = self.pane(pane)?.stored.clone();
        let mut emitted = change.events();
        if queued.is_some() {
            emitted.push(crate::agents::methods::queued(
                pane,
                &state,
                self.now_ms(),
                None,
            )?);
        }
        if needs_attention.is_some() {
            emitted.push(events::attention(&task_for_attention));
        }
        let mut changes = Changes {
            task_blocking: Some(change),
            events: emitted,
            ..Changes::default()
        };
        if needs_attention.is_some() {
            changes
                .attention
                .push(attention(&task_for_attention, pane, self.timestamp()));
        } else {
            changes.remove_attention.push(attention_id);
        }
        self.commit_agent(saved, state, changes, None, json!({}))?;
        Ok(())
    }

    fn commit_block_without_agent(
        &mut self,
        change: TaskBlockingChange,
        needs_attention: bool,
    ) -> Result<()> {
        let mut emitted = change.events();
        let workspace = change.task.workspace_id.clone();
        let task_id = change.task.task_id.clone();
        let pane = needs_attention
            .then(|| self.last_task_pane(&change.task))
            .transpose()?
            .flatten();
        let item = pane.map(|pane| attention(&change.task, &pane, self.timestamp()));
        if item.is_some() {
            emitted.push(events::attention(&change.task));
        }
        let mutation = StorePort::mutate(
            &mut self.store,
            "engine-task",
            &Uuid::new_v4().to_string(),
            "task.block.maintenance",
            |transaction| {
                change.persist(transaction)?;
                let mut events = emitted;
                if let Some(item) = &item {
                    soyeht_store::agents::save_attention(transaction, &workspace, item)?;
                    let items = soyeht_store::agents::attention_in_change(transaction, &workspace)?;
                    events.push(crate::model::attention_changed(&workspace, &items));
                } else if !needs_attention
                    && let Some(changed) =
                        clear_blocking_attention(transaction, &workspace, &task_id)?
                {
                    events.push(changed);
                }
                Ok((json!({}), events))
            },
        )
        .map_err(errors::storage)?;
        self.publish(&mutation.events)
    }
}

fn is_retryable_external_block(task: &Task) -> bool {
    !is_ended(&task.state)
        && task
            .blocking
            .as_ref()
            .is_some_and(|blocking| blocking.kind == BlockingKind::ExternalError)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tasks::task_fixture;

    #[test]
    fn dependency_completion_and_cancellation_have_distinct_outcomes() {
        let mut blocked = task_fixture(TaskState::InProgress);
        blocked.blocking = Some(Blocking {
            kind: BlockingKind::Dependency,
            reason: "waiting".into(),
            dependency_task_id: Some("WS-2".into()),
            retry_count: None,
        });
        blocked.race_id = Some("race-1".into());
        let completed = task_fixture(TaskState::Completed);
        let BlockingAction::DependencyCompleted(released) =
            dependency_action(&blocked, &completed).unwrap()
        else {
            panic!("completed dependency should release the task")
        };
        assert_eq!(released.state, TaskState::Todo);
        assert!(released.owner_pane_id.is_none());
        assert!(released.blocking.is_none());
        assert!(
            released.race_id.is_none(),
            "a released task leaves its race"
        );

        let cancelled = task_fixture(TaskState::Cancelled);
        let BlockingAction::DependencyCancelled(waiting) =
            dependency_action(&blocked, &cancelled).unwrap()
        else {
            panic!("cancelled dependency should require a decision")
        };
        assert_eq!(waiting.state, TaskState::InProgress);
        assert_eq!(waiting.owner_pane_id.as_deref(), Some("pane-1"));
        assert_eq!(waiting.phrase, "blocked: dependency cancelled");
    }

    #[test]
    fn a_dependency_block_that_cannot_advance_rests_for_the_retry_delay() {
        let (mut core, directory) = crate::test_panes::core_with_workspace("workspace-1");
        StorePort::mutate(
            &mut core.store,
            "test",
            "tasks",
            "seed-blocked-task",
            |change| {
                let mut task = task_fixture(TaskState::InProgress);
                task.workspace_id = "workspace-1".into();
                task.task_id = "A-1".into();
                task.owner_pane_id = None;
                task.blocking = Some(Blocking {
                    kind: BlockingKind::Dependency,
                    reason: "waiting".into(),
                    dependency_task_id: Some("A-2".into()),
                    retry_count: None,
                });
                change.insert_task(&task)?;
                Ok((json!({}), Vec::new()))
            },
        )
        .unwrap();

        // The dependency is gone, so the poll fails instead of advancing its row.
        let error = core.advance_task_blocking().unwrap_err();
        assert_eq!(
            errors::kind(&error),
            soyeht_protocol::ErrorKind::InternalError
        );

        crate::tasks::assert_poll_rests_for_retry(&core);
        crate::test_paths::remove_after(core, directory);
    }

    #[test]
    fn external_error_retries_twice_then_needs_information() {
        let mut task = task_fixture(TaskState::InProgress);
        task.blocking = Some(Blocking {
            kind: BlockingKind::ExternalError,
            reason: "service unavailable".into(),
            dependency_task_id: None,
            retry_count: Some(0),
        });
        for expected in [1, 2] {
            let BlockingAction::Retry(next) = external_action(&task, true).unwrap() else {
                panic!("external error should retry")
            };
            assert_eq!(
                next.blocking.as_ref().and_then(|value| value.retry_count),
                Some(expected)
            );
            task = next;
        }
        let BlockingAction::NeedsInformation(waiting) = external_action(&task, true).unwrap()
        else {
            panic!("third decision should require a person")
        };
        assert_eq!(
            waiting.blocking.unwrap().kind,
            BlockingKind::MissingInformation
        );
    }

    #[test]
    fn ended_blocked_tasks_are_not_resurrected_and_stale_retries_are_cleared() {
        let (mut core, directory) = crate::test_panes::core_with_workspace("workspace-1");
        crate::test_panes::insert_agent_pane(&mut core, &directory, "pane-1", "workspace-1");
        StorePort::mutate(&mut core.store, "test", "bug1", "seed-bug1", |change| {
            let mut dep = task_fixture(TaskState::Completed);
            dep.workspace_id = "workspace-1".into();
            dep.task_id = "A-2".into();
            dep.owner_pane_id = None;
            change.insert_task(&dep)?;

            let mut ended = task_fixture(TaskState::Cancelled);
            ended.workspace_id = "workspace-1".into();
            ended.task_id = "A-1".into();
            ended.owner_pane_id = None;
            ended.blocking = Some(Blocking {
                kind: BlockingKind::Dependency,
                reason: "waiting".into(),
                dependency_task_id: Some("A-2".into()),
                retry_count: None,
            });
            change.insert_task(&ended)?;
            change.schedule_task_retry("workspace-1", "A-1", 0)?;

            let mut reblocked = task_fixture(TaskState::InProgress);
            reblocked.workspace_id = "workspace-1".into();
            reblocked.task_id = "A-3".into();
            reblocked.blocking = Some(Blocking {
                kind: BlockingKind::MissingInformation,
                reason: "dependency change needs confirmation".into(),
                dependency_task_id: None,
                retry_count: None,
            });
            change.insert_task(&reblocked)?;
            change.schedule_task_retry("workspace-1", "A-3", 0)?;
            Ok((json!({}), Vec::new()))
        })
        .unwrap();

        core.advance_task_blocking().unwrap();

        let ended = core.store.task("workspace-1", "A-1").unwrap().unwrap();
        assert_eq!(ended.state, TaskState::Cancelled);
        let reblocked = core.store.task("workspace-1", "A-3").unwrap().unwrap();
        assert_eq!(
            reblocked.blocking.unwrap().kind,
            BlockingKind::MissingInformation
        );
        assert!(core.agents.agent("pane-1").state.queue.is_empty());
        assert!(
            core.store
                .due_task_retries(core.now_ms())
                .unwrap()
                .is_empty()
        );
        crate::test_paths::remove_after(core, directory);
    }

    #[test]
    fn external_error_retry_prompt_is_cancelled_when_task_is_moved() {
        let (mut core, directory) = crate::test_panes::core_with_workspace("workspace-1");
        crate::test_panes::insert_agent_pane(&mut core, &directory, "pane-1", "workspace-1");
        let mut task = task_fixture(TaskState::InProgress);
        task.workspace_id = "workspace-1".into();
        task.task_id = "A-1".into();
        task.blocking = Some(Blocking {
            kind: BlockingKind::ExternalError,
            reason: "upstream timeout".into(),
            dependency_task_id: None,
            retry_count: Some(0),
        });
        StorePort::mutate(&mut core.store, "test", "ext-retry", "seed", |change| {
            change.insert_task(&task)?;
            change.schedule_task_retry("workspace-1", "A-1", 0)?;
            let attempt = crate::tasks::rules::tests::attempt_fixture(&task);
            change.insert_attempt("workspace-1", "A-1", &attempt)?;
            Ok((json!({}), Vec::new()))
        })
        .unwrap();

        core.advance_task_blocking().unwrap();
        let queue = &core.agents.agent("pane-1").state.queue;
        assert_eq!(queue.len(), 1);
        assert!(
            queue[0]
                .prompt_id
                .starts_with(&super::super::feedback::prompt_prefix("A-1")),
            "retry prompt id must use feedback prefix: {}",
            queue[0].prompt_id
        );

        move_task_to_todo(&mut core, "A-1", "mv-retry");
        assert!(core.agents.agent("pane-1").state.queue.is_empty());
        crate::test_paths::remove_after(core, directory);
    }

    fn move_task_to_todo(core: &mut Core, task_id: &str, key: &str) {
        let (conn, _rx) = crate::test_panes::human_client(core);
        core.clients.get_mut(&conn).unwrap().scope = "local:test".into();
        let raw = json!({"workspaceId": "workspace-1", "taskId": task_id,
            "state": "todo", "reason": "returning to queue", "idempotencyKey": key});
        core.task_author(&conn, soyeht_protocol::method::TASK_MOVE, &raw)
            .unwrap();
    }

    #[test]
    fn a_blocked_task_without_an_executor_asks_for_the_person() {
        let (mut core, directory) = crate::test_panes::core_with_workspace("workspace-1");
        crate::test_panes::insert_agent_pane(&mut core, &directory, "pane-1", "workspace-1");
        StorePort::mutate(&mut core.store, "test", "stranded", "seed", |change| {
            for (id, state) in [("A-2", TaskState::Cancelled), ("A-5", TaskState::Completed)] {
                let mut dep = task_fixture(state);
                dep.task_id = id.into();
                dep.owner_pane_id = None;
                change.insert_task(&dep)?;
            }
            let specs = [
                ("A-1", BlockingKind::Dependency, "waiting", Some("A-2")),
                ("A-3", BlockingKind::ExternalError, "quota", None),
                ("A-4", BlockingKind::Dependency, "waiting", Some("A-5")),
            ];
            for (id, kind, reason, dep_id) in specs {
                let mut item = task_fixture(TaskState::Todo);
                item.task_id = id.into();
                let attempt = crate::tasks::rules::tests::attempt_fixture(&item);
                item.owner_pane_id = None;
                item.blocking = Some(Blocking {
                    kind,
                    reason: reason.into(),
                    dependency_task_id: dep_id.map(Into::into),
                    retry_count: (dep_id.is_none()).then_some(0),
                });
                change.insert_task(&item)?;
                change.insert_attempt("workspace-1", id, &attempt)?;
            }
            change.schedule_task_retry("workspace-1", "A-3", 0)?;
            let stale = attention(&task_fixture(TaskState::Todo), "pane-1", "now".into());
            let stale = AttentionItem {
                attention_id: attention_id("A-4"),
                ..stale
            };
            soyeht_store::agents::save_attention(change, "workspace-1", &stale)?;
            Ok((json!({}), Vec::new()))
        })
        .unwrap();
        core.advance_task_blocking().unwrap();

        let items = soyeht_store::agents::attention(&core.store, "workspace-1").unwrap();
        let mut ids: Vec<_> = items.iter().map(|i| i.attention_id.as_str()).collect();
        ids.sort();
        assert_eq!(ids, vec![attention_id("A-1"), attention_id("A-3")]);
        assert!(items.iter().all(|i| i.pane_id == "pane-1"));

        move_task_to_todo(&mut core, "A-2", "mv-reopen");
        core.advance_task_blocking().unwrap();
        let reopened = core.store.task("workspace-1", "A-1").unwrap().unwrap();
        assert_eq!(reopened.phrase, "blocked: waiting for A-2");
        let after = soyeht_store::agents::attention(&core.store, "workspace-1").unwrap();
        let after_ids: Vec<_> = after.iter().map(|i| i.attention_id.as_str()).collect();
        assert_eq!(after_ids, vec![attention_id("A-3")]);
        crate::test_paths::remove_after(core, directory);
    }
}
