use super::{api::task, apply_move, dispatching, events, feedback};
use crate::{
    agents::{Changes, methods::cancel, queued_cancel},
    core::Core,
    errors::{self, Result},
    ports::StorePort,
};
use serde_json::{Value, json};
use soyeht_protocol::{
    Attempt, AttemptResult, AttentionItem, ErrorKind, Task, TaskMove, TaskMoveParams, TaskState,
    method,
};
use soyeht_store::{
    agents,
    database::{Change, Result as StoreResult},
};
use uuid::Uuid;

fn closing_result(state: &TaskState) -> AttemptResult {
    match state {
        TaskState::Completed => AttemptResult::Completed,
        TaskState::Cancelled => AttemptResult::Cancelled,
        _ => AttemptResult::Returned,
    }
}

pub(crate) struct TaskHumanMove {
    expected_version: u32,
    task: Task,
    movement: TaskMove,
    attempt: Option<Attempt>,
}

impl TaskHumanMove {
    pub(crate) fn persist(&self, change: &Change<'_>) -> StoreResult<()> {
        if let Some(attempt) = &self.attempt {
            change.replace_attempt(&self.task.workspace_id, &self.task.task_id, attempt)?;
        }
        change.replace_task(&self.task, self.expected_version)?;
        change.insert_move(&self.task.workspace_id, &self.task.task_id, &self.movement)
    }

    pub(crate) fn events(&self) -> Vec<(String, Value)> {
        vec![
            events::moved(&self.task, &self.movement),
            events::updated(&self.task),
            events::phrase_changed(&self.task),
        ]
    }
}

impl Core {
    pub(super) fn task_move(
        &mut self,
        connection: &str,
        raw: &Value,
        params: TaskMoveParams,
    ) -> Result<Value> {
        let actor = self.task_actor(connection)?;
        if !actor.role.is_person() {
            return Err(errors::forbidden_role("Only a person may move task cards"));
        }
        if let Some(result) = self.repeated_mutation(connection, method::TASK_MOVE, raw)? {
            return Ok(result);
        }
        let current = task(&self.store, &params.workspace_id, &params.task_id)?;
        let subitems = self
            .store
            .task_subitems(&params.workspace_id, &params.task_id)
            .map_err(errors::storage)?;
        let reason = params.reason.trim().to_owned();
        let move_result = apply_move(
            &current,
            params.state,
            self.actor_name(&actor)?,
            reason.clone(),
            self.timestamp(),
            &subitems,
        );
        let (updated, movement) = match move_result {
            Ok(value) => value,
            Err(error) => {
                if errors::kind(&error) == ErrorKind::TransitionRefused {
                    self.record_refused_move(&current, &error.to_string())?;
                }
                return Err(error);
            }
        };
        let cleared_attention = self.cleared_move_attention(&current, &updated)?;
        let attempt = self.closed_attempt_for_move(&current, &updated, &reason)?;
        let change = TaskHumanMove {
            expected_version: current.version,
            task: updated,
            movement,
            attempt,
        };
        if let Some(pane) = current.owner_pane_id.as_deref()
            && change.task.owner_pane_id.is_none()
        {
            return self.move_owned_task(connection, raw, pane, change, cleared_attention);
        }
        self.persist_human_move(connection, raw, change, cleared_attention)
    }

    fn cleared_move_attention(&self, current: &Task, updated: &Task) -> Result<Vec<AttentionItem>> {
        let refused = format!("task:{}:move-refused", current.task_id);
        let blocking = (updated.blocking.is_none() || updated.owner_pane_id.is_none())
            .then(|| super::blocking::attention_id(&current.task_id));
        let feedback = (updated.state != TaskState::InReview || updated.owner_pane_id.is_none())
            .then(|| feedback::attention_id(&current.task_id));
        let mut ids = vec![refused.as_str()];
        if let Some(id) = blocking.as_deref() {
            ids.push(id);
        }
        if let Some(id) = feedback.as_deref() {
            ids.push(id);
        }
        super::blocking::matching_attention(&self.store, &current.workspace_id, &ids)
    }

    fn refused_move_attention(&self, task: &Task) -> Result<Option<AttentionItem>> {
        let attention_id = format!("task:{}:move-refused", task.task_id);
        Ok(agents::attention(&self.store, &task.workspace_id)
            .map_err(errors::storage)?
            .into_iter()
            .find(|item| item.attention_id == attention_id))
    }

    fn record_refused_move(&mut self, task: &Task, reason: &str) -> Result<()> {
        let Some(pane) = task.owner_pane_id.as_deref() else {
            return Ok(());
        };
        let prior = self.refused_move_attention(task)?;
        let item = AttentionItem {
            attention_id: format!("task:{}:move-refused", task.task_id),
            pane_id: pane.into(),
            request_id: None,
            message: format!("Move refused for {}: {reason}", task.task_id),
            created_at: prior
                .as_ref()
                .map_or_else(|| self.timestamp(), |item| item.created_at.clone()),
        };
        if prior.as_ref() == Some(&item) {
            return Ok(());
        }
        let workspace = task.workspace_id.clone();
        let mutation = StorePort::mutate(
            &mut self.store,
            "engine-task-move",
            &Uuid::new_v4().to_string(),
            "refused-task-move",
            |change| {
                agents::save_attention(change, &workspace, &item)?;
                let items = agents::attention_in_change(change, &workspace)?;
                Ok((
                    json!({}),
                    vec![
                        events::attention(task),
                        crate::model::attention_changed(&workspace, &items),
                    ],
                ))
            },
        )
        .map_err(errors::storage)?;
        self.publish(&mutation.events)
    }

    fn closed_attempt_for_move(
        &self,
        current: &Task,
        updated: &Task,
        reason: &str,
    ) -> Result<Option<Attempt>> {
        if current.owner_pane_id.is_none() || updated.owner_pane_id.is_some() {
            return Ok(None);
        }
        let mut attempt = self.open_attempt(current)?;
        attempt.end = Some(self.timestamp());
        attempt.result = Some(closing_result(&updated.state));
        attempt.summary = Some(reason.into());
        Ok(Some(attempt))
    }

    fn move_owned_task(
        &mut self,
        connection: &str,
        raw: &Value,
        pane: &str,
        movement: TaskHumanMove,
        cleared_attention: Vec<AttentionItem>,
    ) -> Result<Value> {
        let mut state = self.agent_state(pane)?;
        let mut saved = self.pane(pane)?.stored.clone();
        let first = dispatching::first_prompt_id(&movement.task);
        let feedback = feedback::prompt_prefix(&movement.task.task_id);
        let mut changes = Changes {
            task_human_move: Some(movement),
            ..Changes::default()
        };
        for item in cleared_attention {
            changes.remove_attention.push(item.attention_id);
        }
        // Before the running turn is cancelled, which holds what then waits.
        queued_cancel::cancel_waiting(&mut state, &mut saved, &mut changes, self.now_ms(), |id| {
            id == first || id.starts_with(&feedback)
        })?;
        if state.active.is_some() {
            cancel(
                &self.store,
                pane,
                &mut state,
                &mut saved,
                &mut changes,
                self.now_ms(),
                &self.timestamp(),
            )?;
        }
        let task = changes
            .task_human_move
            .as_ref()
            .map(|change| change.task.clone())
            .ok_or_else(|| errors::internal("Task move disappeared before commit"))?;
        let mutation = self.commit_agent(
            saved,
            state,
            changes,
            Some((connection, method::TASK_MOVE, raw)),
            json!({"task":task}),
        )?;
        if !mutation.repeated {
            // Now, not with the next tick: a dispatch before it would forget this pane. The move is
            // done, so a pane that cannot be closed or started does not refuse it.
            let released = dispatching::release_pane_of_taken_back(self, &task, pane);
            self.background.report("task_move_release_pane", &released);
        }
        Ok(mutation.result)
    }

    fn persist_human_move(
        &mut self,
        connection: &str,
        raw: &Value,
        movement: TaskHumanMove,
        cleared_attention: Vec<AttentionItem>,
    ) -> Result<Value> {
        let result = json!({"task":movement.task});
        let mutation = self.mutate(connection, method::TASK_MOVE, raw, move |change| {
            movement.persist(change)?;
            let mut emitted = movement.events();
            let cleared = super::blocking::remove_attention(
                change,
                &movement.task.workspace_id,
                &cleared_attention,
            )?;
            emitted.extend(cleared);
            Ok((result, emitted))
        })?;
        Ok(mutation.result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn closing_results_distinguish_return_cancel_and_completion() {
        assert_eq!(closing_result(&TaskState::Todo), AttemptResult::Returned);
        assert_eq!(
            closing_result(&TaskState::Cancelled),
            AttemptResult::Cancelled
        );
        assert_eq!(
            closing_result(&TaskState::Completed),
            AttemptResult::Completed
        );
    }

    fn human_core() -> (Core, std::path::PathBuf, String) {
        let (mut core, directory) = crate::test_panes::core_with_workspace("workspace-1");
        crate::test_panes::insert_agent_pane(&mut core, &directory, "pane-1", "workspace-1");
        let (conn, _rx) = crate::test_panes::human_client(&mut core);
        core.clients.get_mut(&conn).unwrap().scope = "local:test".into();
        (core, directory, conn)
    }

    fn ends_with_no_attention(core: Core, directory: std::path::PathBuf) {
        let left = agents::attention(&core.store, "workspace-1").unwrap();
        assert!(left.is_empty(), "{left:?}");
        crate::test_paths::remove_after(core, directory);
    }

    #[test]
    fn moving_or_unblocking_a_task_clears_its_attention_with_or_without_a_pane() {
        let (mut core, directory, conn) = human_core();
        let blocking: soyeht_protocol::Blocking =
            serde_json::from_value(json!({"kind":"missing_information","reason":"need input"}))
                .unwrap();
        StorePort::mutate(&mut core.store, "test", "seed", "seed", |tx| {
            for (id, state, owner) in [
                ("A-1", TaskState::InProgress, Some("pane-1")),
                ("A-2", TaskState::InProgress, None),
                // The agent gave it back, blocked as it was.
                ("A-3", TaskState::Todo, None),
                // In review, with failed checks.
                ("A-4", TaskState::InReview, Some("pane-1")),
                ("A-5", TaskState::InReview, None),
            ] {
                let in_review = state == TaskState::InReview;
                let mut task = crate::tasks::task_fixture(state);
                task.workspace_id = "workspace-1".into();
                task.task_id = id.into();
                task.owner_pane_id = owner.map(str::to_owned);
                task.blocking = (!in_review).then(|| blocking.clone());
                tx.insert_task(&task)?;
                if owner.is_some() {
                    let mut attempt = crate::tasks::rules::tests::attempt_fixture(&task);
                    attempt.n = task.current_attempt;
                    attempt.pane_id = "pane-1".into();
                    tx.insert_attempt("workspace-1", id, &attempt)?;
                }
                let item = if in_review {
                    feedback::attention_fixture(id)
                } else {
                    crate::tasks::blocking::attention(&task, "pane-1", "then".into())
                };
                agents::save_attention(tx, "workspace-1", &item)?;
            }
            Ok((json!({}), Vec::new()))
        })
        .unwrap();
        for (id, target, key) in [
            ("A-1", Some("todo"), "m1"),
            ("A-2", Some("cancelled"), "m2"),
            ("A-3", None, "m3"),
            ("A-4", Some("completed"), "m4"),
            ("A-5", Some("cancelled"), "m5"),
        ] {
            let before = core.store.replay(0).unwrap().0;
            let mut raw = json!({
                "workspaceId":"workspace-1","taskId":id,"reason":"moving","idempotencyKey":key
            });
            if let Some(target) = target {
                raw["state"] = target.into();
                let params: TaskMoveParams = serde_json::from_value(raw.clone()).unwrap();
                core.task_move(&conn, &raw, params).unwrap();
            } else {
                core.task_author(&conn, method::TASK_UNBLOCK, &raw).unwrap();
            }
            assert_eq!(
                crate::tasks::attention_changed_since(&mut core, before),
                1,
                "expected one attention_changed for {id}"
            );
        }
        ends_with_no_attention(core, directory);
    }

    fn author_reply(core: &mut Core, conn: &str, method: &str, raw: &Value) -> Value {
        let crate::dispatch::Outcome::Reply(reply) = core.task_author(conn, method, raw).unwrap()
        else {
            panic!("{method} must reply");
        };
        reply
    }

    #[test]
    fn idempotent_retries_replay_task_update_and_task_move() {
        let (mut core, directory, conn) = human_core();
        let mut task = crate::tasks::task_fixture(TaskState::InProgress);
        task.workspace_id = "workspace-1".into();
        task.task_id = "WS-1".into();
        let version = task.version;
        StorePort::mutate(&mut core.store, "test", "seed-idem", "seed", |tx| {
            tx.insert_task(&task)?;
            tx.insert_attempt(
                "workspace-1",
                "WS-1",
                &crate::tasks::rules::tests::attempt_fixture(&task),
            )?;
            Ok((json!({}), Vec::new()))
        })
        .unwrap();

        let update_raw = json!({
            "workspaceId": "workspace-1",
            "taskId": "WS-1",
            "version": version,
            "title": "Updated title",
            "idempotencyKey": "upd-1"
        });
        let first_update = author_reply(&mut core, &conn, method::TASK_UPDATE, &update_raw);
        let retry_update = author_reply(&mut core, &conn, method::TASK_UPDATE, &update_raw);
        assert_eq!(retry_update, first_update);

        for (target, key) in [("in_review", "mv-review"), ("completed", "mv-done")] {
            let move_raw = json!({
                "workspaceId": "workspace-1",
                "taskId": "WS-1",
                "state": target,
                "reason": "advance",
                "idempotencyKey": key
            });
            let first = author_reply(&mut core, &conn, method::TASK_MOVE, &move_raw);
            let retry = author_reply(&mut core, &conn, method::TASK_MOVE, &move_raw);
            assert_eq!(retry, first);
        }
        ends_with_no_attention(core, directory);
    }
}
