//! `task.request_review`: validated under the Core lock, git off it, then
//! validated again and started under it (ADR 0079).

use super::{
    api::parameters,
    apply_request_review,
    review::{ReviewCheckpoint, review_repository},
};
use crate::{
    core::Core,
    dispatch::Outcome,
    errors::{self, Result},
    offload::Offload,
};
use serde_json::Value;
use soyeht_protocol::{Task, TaskRequestReviewParams, method};
use soyeht_store::tasks::{ReviewStage, TaskReviewRecord};
use std::{path::PathBuf, time::Duration};

/// git runs several commands for a review snapshot, each with its own deadline.
const REVIEW_INSPECTION_TIMEOUT: Duration = Duration::from_secs(300);

/// A validated `task.request_review`, captured under the Core lock before
/// git inspects its repository off the lock (ADR 0079).
pub(crate) struct ReviewRequest {
    pub(crate) current: Task,
    pub(crate) updated: Task,
    pub(crate) actor: String,
    pub(crate) reason: String,
    pub(crate) repository: PathBuf,
}

impl Core {
    /// Validates under the Core lock, inspects the repository with git off
    /// it, then validates again and starts the reviewer under it (ADR 0079).
    pub(crate) fn task_request_review(&mut self, connection: &str, raw: &Value) -> Result<Outcome> {
        if let Some(result) =
            self.repeated_mutation(connection, method::TASK_REQUEST_REVIEW, raw)?
        {
            return Ok(Outcome::Reply(result));
        }
        let params: TaskRequestReviewParams = parameters(raw)?;
        let repository = self.review_request(connection, raw, &params)?.repository;
        let revision = self.revision.clone();
        let connection = connection.to_owned();
        let raw = raw.clone();
        Ok(Outcome::Offload(Offload::new(
            "Task review inspection timed out",
            REVIEW_INSPECTION_TIMEOUT,
            {
                let repository = repository.clone();
                move || revision.with(|port| port.inspect(&repository))
            },
            move |core, snapshot| {
                if let Some(result) =
                    core.repeated_mutation(&connection, method::TASK_REQUEST_REVIEW, &raw)?
                {
                    return Ok(Outcome::Reply(result));
                }
                let snapshot = snapshot?;
                // The task may have changed while git ran.
                let request = core.review_request(&connection, &raw, &params)?;
                if request.repository != repository {
                    return Err(errors::stale_attempt(
                        "Task repository changed during review inspection",
                    ));
                }
                core.begin_task_review(&connection, &raw, request, snapshot)
                    .map(Outcome::Reply)
            },
        )))
    }

    fn review_request(
        &self,
        connection: &str,
        raw: &Value,
        params: &TaskRequestReviewParams,
    ) -> Result<ReviewRequest> {
        let (actor, current) =
            self.executor_task(connection, raw, &params.workspace_id, &params.task_id)?;
        let subitems = self
            .store
            .task_subitems(&params.workspace_id, &params.task_id)
            .map_err(errors::storage)?;
        let updated = apply_request_review(&current, &subitems)?;
        self.inactive_task_review(&current)?;
        Ok(ReviewRequest {
            repository: review_repository(self, &current)?,
            actor: self.actor_name(&actor)?,
            reason: params
                .reason
                .clone()
                .unwrap_or_else(|| "review requested".into()),
            current,
            updated,
        })
    }

    /// The task's review record, refusing a review that is still active.
    pub(crate) fn inactive_task_review(
        &self,
        task: &Task,
    ) -> Result<Option<TaskReviewRecord<ReviewCheckpoint>>> {
        let existing: Option<TaskReviewRecord<ReviewCheckpoint>> = self
            .store
            .task_review(&task.workspace_id, &task.task_id, task.current_attempt)
            .map_err(errors::storage)?;
        if existing
            .as_ref()
            .is_some_and(|item| item.stage != ReviewStage::Resolved)
        {
            return Err(errors::transition_refused("Task review is already active"));
        }
        Ok(existing)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        offload::SharedPort,
        ports::StorePort,
        tasks::{
            revision::{RevisionPort, RevisionSnapshot},
            rules::tests::{attempt_fixture, task_fixture},
        },
        test_panes::{connect_as, core_with_workspace, insert_agent_pane},
    };
    use serde_json::json;
    use soyeht_protocol::{Role, TaskCheckState, TaskReviewState, TaskState};
    use std::path::Path;

    struct StubRevision;

    impl RevisionPort for StubRevision {
        fn inspect(&mut self, _repository: &Path) -> Result<RevisionSnapshot> {
            Ok(RevisionSnapshot {
                head: "deadbeef".into(),
                check_state: TaskCheckState::Unknown,
                review_state: TaskReviewState::None,
                summary: "1 changed path".into(),
                log_tail: String::new(),
                fingerprint: "fp-review-retry".into(),
                changed_paths: vec!["src/app.rs".into()],
                changed_surfaces: Vec::new(),
            })
        }
    }

    #[test]
    fn concurrent_request_review_retries_replay_the_first_answer_after_offload() {
        let (mut core, directory) = core_with_workspace("ws");
        core.revision = SharedPort::new(Box::new(StubRevision));
        insert_agent_pane(&mut core, &directory, "pane-1", "ws");
        let mut task = task_fixture(TaskState::InProgress);
        task.workspace_id = "ws".into();
        task.task_id = "WS-1".into();
        task.owner_pane_id = Some("pane-1".into());
        StorePort::mutate(&mut core.store, "test", "seed", "seed-review", |change| {
            change.insert_task(&task)?;
            change.insert_attempt("ws", "WS-1", &attempt_fixture(&task))?;
            Ok((json!({}), Vec::new()))
        })
        .unwrap();
        let connection = connect_as(&mut core, Role::Agent, None);
        if let Some(actor) = core.clients.get_mut(&connection).unwrap().actor.as_mut() {
            actor.pane_id = Some("pane-1".into());
        }
        let generation = core.pane("pane-1").unwrap().stored.pane.generation;
        let raw = json!({
            "workspaceId": "ws",
            "taskId": "WS-1",
            "paneId": "pane-1",
            "sessionGeneration": generation,
            "attempt": task.current_attempt,
            "idempotencyKey": "review-once"
        });

        let Outcome::Offload(first) = core.task_request_review(&connection, &raw).unwrap() else {
            panic!("first request offloads git inspection")
        };
        let Outcome::Offload(second) = core.task_request_review(&connection, &raw).unwrap() else {
            panic!("second concurrent request offloads before first commits")
        };
        let Outcome::Reply(first_reply) = first.run_inline(&mut core).unwrap() else {
            panic!("first offload replies")
        };
        let Outcome::Reply(second_reply) = second.run_inline(&mut core).unwrap() else {
            panic!("second offload replays the first reply")
        };

        assert_eq!(second_reply, first_reply);
        crate::test_paths::remove_after(core, directory);
    }
}
