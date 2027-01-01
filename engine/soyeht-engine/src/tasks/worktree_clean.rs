//! `task.worktree.clean`: validated under the Core lock, `wt` and `lsof` off it
//! (ADR 0079).

use super::worktree::CleanOutcome;
use crate::{
    dispatch::Outcome,
    errors::{self, Result},
    offload::Offload,
};
use serde_json::Value;
use soyeht_protocol::{Task, TaskState, TaskWorktreeCleanParams, TaskWorktreeCleanResult, method};
use std::{
    path::{Path, PathBuf},
    time::Duration,
};

/// A list, a process scan and a removal, plus a wait behind other `wt` users.
const CLEAN_TIMEOUT: Duration = Duration::from_secs(300);

fn clean_key(workspace: &str, task_id: &str) -> String {
    format!("task_clean:{workspace}:{task_id}")
}

impl crate::core::Core {
    /// Whether the worktree of the task is being removed: nothing starts in it meanwhile.
    pub(super) fn is_cleaning_worktree(&self, workspace: &str, task_id: &str) -> bool {
        self.background.is_held(&clean_key(workspace, task_id))
    }

    /// Validates under the Core lock, runs `wt` and `lsof` off it, and
    /// records the result under it (ADR 0079).
    pub(crate) fn task_worktree_clean(&mut self, connection: &str, raw: &Value) -> Result<Outcome> {
        if let Some(result) =
            self.repeated_mutation(connection, method::TASK_WORKTREE_CLEAN, raw)?
        {
            return Ok(Outcome::Reply(result));
        }
        let params: TaskWorktreeCleanParams = crate::tasks::api::parameters(raw)?;
        let actor = self.task_actor(connection)?;
        if !actor.role.is_person() {
            return Err(errors::forbidden_role("Worktree cleanup requires a person"));
        }
        let task = crate::tasks::api::task(&self.store, &params.workspace_id, &params.task_id)?;
        if let Some(reason) = self.active_worktree_refusal(&task)? {
            return self
                .persist_clean_result(
                    connection,
                    raw,
                    None,
                    CleanOutcome {
                        cleaned: false,
                        reason: Some(reason.into()),
                    },
                )
                .map(Outcome::Reply);
        }
        let Some(worktree) = task.worktree.clone() else {
            return self
                .persist_clean_result(
                    connection,
                    raw,
                    None,
                    CleanOutcome {
                        cleaned: false,
                        reason: Some("Task has no worktree".into()),
                    },
                )
                .map(Outcome::Reply);
        };
        let repository =
            PathBuf::from(crate::model::workspace(&self.store, &params.workspace_id)?.path);
        let worktrees = self.worktrees.clone();
        let connection = connection.to_owned();
        let raw = raw.clone();
        let key = clean_key(&task.workspace_id, &task.task_id);
        self.background.hold(&key, CLEAN_TIMEOUT * 2);
        Ok(Outcome::Offload(Offload::new(
            "Worktree cleanup timed out",
            CLEAN_TIMEOUT,
            move || {
                worktrees.with(|port| {
                    port.clean(&repository, Path::new(&worktree.path), &worktree.branch)
                })
            },
            move |core, outcome| {
                core.background.release(&key);
                core.persist_clean_result(&connection, &raw, Some(&task), outcome?)
                    .map(Outcome::Reply)
            },
        )))
    }

    fn active_worktree_refusal(&self, task: &Task) -> Result<Option<&'static str>> {
        if task.state == TaskState::InProgress {
            return Ok(Some("Task is still in progress"));
        }
        let pane_open = task.owner_pane_id.as_deref().is_some_and(|pane_id| {
            self.panes
                .get(pane_id)
                .is_some_and(|pane| !pane.stored.closed)
        });
        if pane_open {
            return Ok(Some("Task pane is still open"));
        }
        let active_dispatch = self
            .store
            .dispatch_checkpoint(&task.workspace_id, &task.task_id)
            .map_err(errors::storage)?
            .is_some_and(|checkpoint| checkpoint.stage != "prompt_accepted");
        if active_dispatch {
            return Ok(Some("Task dispatch is still in progress"));
        }
        if self.is_cleaning_worktree(&task.workspace_id, &task.task_id) {
            return Ok(Some("Worktree cleanup is already in progress"));
        }
        Ok(None)
    }

    fn persist_clean_result(
        &mut self,
        connection: &str,
        raw: &Value,
        asked: Option<&Task>,
        outcome: CleanOutcome,
    ) -> Result<Value> {
        if let Some(result) =
            self.repeated_mutation(connection, method::TASK_WORKTREE_CLEAN, raw)?
        {
            return Ok(result);
        }
        let cleared = match asked.filter(|_| outcome.cleaned) {
            Some(asked) => {
                let current =
                    crate::tasks::api::task(&self.store, &asked.workspace_id, &asked.task_id)?;
                // A dispatch that began meanwhile made the folder again.
                let same = current.current_attempt == asked.current_attempt
                    && current.worktree == asked.worktree;
                let version = crate::tasks::next_version(&current)?;
                same.then(|| {
                    let expected = current.version;
                    let updated = Task {
                        version,
                        worktree: None,
                        ..current
                    };
                    (expected, updated)
                })
            }
            None => None,
        };
        let result = serde_json::to_value(TaskWorktreeCleanResult {
            cleaned: outcome.cleaned,
            reason: outcome.reason,
        })
        .map_err(|_| errors::internal("Worktree cleanup result serialization failed"))?;
        let stored = result.clone();
        let mutation = self.mutate(
            connection,
            method::TASK_WORKTREE_CLEAN,
            raw,
            move |change| {
                let mut published = Vec::new();
                if let Some((expected, updated)) = &cleared {
                    change.replace_task(updated, *expected)?;
                    published.push(crate::tasks::events::updated(updated));
                }
                Ok((stored, published))
            },
        )?;
        Ok(mutation.result)
    }
}

#[cfg(test)]
mod tests {
    use crate::{
        core::Core,
        dispatch::Outcome,
        offload::SharedPort,
        ports::{StorePort, testing::Worktrees},
        tasks::rules::tests::task_fixture,
        test_panes::{connect_as, core_with_workspace, insert_agent_pane},
    };
    use serde_json::json;
    use soyeht_protocol::{Role, TaskState, TaskWorktree};

    /// A task that has a worktree, and a person who may clean it.
    fn seeded(state: TaskState, pane: Option<&str>) -> (Core, std::path::PathBuf, String) {
        let (mut core, directory) = core_with_workspace("ws-clean");
        if let Some(pane_id) = pane {
            insert_agent_pane(&mut core, &directory, pane_id, "ws-clean");
        }
        StorePort::mutate(&mut core.store, "test", "seed", "seed-clean", |change| {
            let mut task = task_fixture(state);
            task.workspace_id = "ws-clean".into();
            task.task_id = "WS-1".into();
            task.owner_pane_id = pane.map(Into::into);
            task.worktree = Some(TaskWorktree {
                path: directory.to_string_lossy().into(),
                branch: "task/ws-1".into(),
            });
            change.insert_task(&task)?;
            Ok((json!({}), Vec::new()))
        })
        .unwrap();
        core.worktrees = SharedPort::new(Box::new(Worktrees { failures: 0 }));
        let person = connect_as(&mut core, Role::HumanLocal, None);
        (core, directory, person)
    }

    fn clean(core: &mut Core, person: &str, key: &str) -> Outcome {
        let raw = json!({"workspaceId":"ws-clean","taskId":"WS-1","idempotencyKey":key});
        core.task_worktree_clean(person, &raw).unwrap()
    }

    fn refusal(state: TaskState, pane: Option<&str>) -> Option<String> {
        let (mut core, directory, person) = seeded(state, pane);
        let Outcome::Reply(reply) = clean(&mut core, &person, "k") else {
            panic!("expected synchronous refusal")
        };
        crate::test_paths::remove_after(core, directory);
        assert_eq!(reply["cleaned"], false);
        reply["reason"].as_str().map(str::to_owned)
    }

    #[test]
    fn clean_refuses_an_in_progress_task_or_one_with_an_open_pane() {
        let running = refusal(TaskState::InProgress, None);
        assert_eq!(running.as_deref(), Some("Task is still in progress"));
        let open = refusal(TaskState::InReview, Some("pane-1"));
        assert_eq!(open.as_deref(), Some("Task pane is still open"));
    }

    #[test]
    fn a_cleaned_worktree_leaves_the_task_unless_a_dispatch_began_meanwhile() {
        for began in [false, true] {
            let (mut core, directory, person) = seeded(TaskState::Completed, None);
            let Outcome::Offload(offload) = clean(&mut core, &person, "k1") else {
                panic!("expected offloaded worktree cleanup")
            };
            let mut task = core.store.task("ws-clean", "WS-1").unwrap().unwrap();
            if began {
                task.current_attempt += 1;
                task.version += 1;
                let claimed = StorePort::mutate(&mut core.store, "test", "claim", "began", |c| {
                    let replaced = c.replace_task(&task, task.version - 1);
                    replaced.map(|()| (json!({}), Vec::new()))
                });
                claimed.unwrap();
            }
            let Outcome::Reply(reply) = offload.run_inline(&mut core).unwrap() else {
                panic!("expected cleanup reply")
            };
            assert_eq!(reply["cleaned"], true);
            let after = core.store.task("ws-clean", "WS-1").unwrap().unwrap();
            assert_eq!(after.worktree.is_some(), began);
            assert_eq!(after.version > task.version, !began);
            crate::test_paths::remove_after(core, directory);
        }
    }

    #[test]
    fn clean_in_flight_refuses_dispatch_and_second_clean_until_finished() {
        let (mut core, directory, person) = seeded(TaskState::Todo, None);
        let Outcome::Offload(offload) = clean(&mut core, &person, "k-clean-1") else {
            panic!("expected offloaded worktree cleanup")
        };

        let dispatch = json!({"workspaceId":"ws-clean","taskId":"WS-1","idempotencyKey":"k-disp",
            "preset":{"workspaceDefault":false,"harness":"test"}});
        let refused = core
            .task_dispatch(&person, &dispatch)
            .map(drop)
            .unwrap_err();
        assert_eq!(
            crate::errors::kind(&refused),
            crate::errors::kind(&crate::errors::worktree_unavailable(""))
        );

        let Outcome::Reply(second) = clean(&mut core, &person, "k-clean-2") else {
            panic!("expected synchronous refusal for concurrent clean")
        };
        assert_eq!(second["cleaned"], false);

        let Outcome::Reply(reply) = offload.run_inline(&mut core).unwrap() else {
            panic!("expected cleanup reply")
        };
        assert_eq!(reply["cleaned"], true);

        assert!(matches!(
            core.task_dispatch(&person, &dispatch).unwrap(),
            Outcome::Offload(_)
        ));
        crate::test_paths::remove_after(core, directory);
    }

    fn reserved() -> soyeht_store::tasks::DispatchCheckpoint {
        soyeht_store::tasks::DispatchCheckpoint {
            stage: "reserved".into(),
            worktree_path: None,
            branch: Some("task/ws-1".into()),
            pane_id: Some("pane-1".into()),
        }
    }

    #[test]
    fn clean_refuses_while_a_dispatch_checkpoint_is_still_active() {
        let (mut core, directory, person) = seeded(TaskState::Todo, None);
        let active = reserved();
        core.store
            .record_dispatch_checkpoint("ws-clean", "WS-1", &active)
            .unwrap();

        let Outcome::Reply(reply) = clean(&mut core, &person, "k-active") else {
            panic!("expected synchronous refusal for active dispatch")
        };
        assert_eq!(reply["cleaned"], false);
        assert_eq!(reply["reason"], "Task dispatch is still in progress");

        let done = soyeht_store::tasks::DispatchCheckpoint {
            stage: "prompt_accepted".into(),
            ..active
        };
        core.store
            .record_dispatch_checkpoint("ws-clean", "WS-1", &done)
            .unwrap();
        let Outcome::Offload(offload) = clean(&mut core, &person, "k-done") else {
            panic!("expected offloaded cleanup once dispatch checkpoint is done")
        };
        offload.run_inline(&mut core).unwrap();
        crate::test_paths::remove_after(core, directory);
    }

    #[test]
    fn a_claimed_task_waits_for_the_cleanup_of_its_worktree() {
        let (mut core, directory, person) = seeded(TaskState::Todo, None);
        insert_agent_pane(&mut core, &directory, "pane-1", "ws-clean");
        let Outcome::Offload(offload) = clean(&mut core, &person, "k-clean-race") else {
            panic!("expected offloaded worktree cleanup")
        };
        StorePort::mutate(&mut core.store, "test", "claim-next", "claim", |change| {
            let claimed = change.reserve_next_task("ws-clean", "pane-1", "test", "model", "now")?;
            assert!(claimed.is_some());
            change.save_dispatch_checkpoint("ws-clean", "WS-1", &reserved())?;
            Ok((json!({}), Vec::new()))
        })
        .unwrap();

        core.advance_task_dispatches().unwrap();
        let during = core
            .store
            .dispatch_checkpoint("ws-clean", "WS-1")
            .unwrap()
            .unwrap();
        assert_eq!(during.stage, "reserved");

        offload.run_inline(&mut core).unwrap();
        core.advance_task_dispatches().unwrap();
        let after = core
            .store
            .dispatch_checkpoint("ws-clean", "WS-1")
            .unwrap()
            .unwrap();
        assert_eq!(after.stage, "worktree_created");
        crate::test_paths::remove_after(core, directory);
    }
}
