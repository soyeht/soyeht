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

impl crate::core::Core {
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
        if let Some(reason) = self.active_worktree_refusal(&task) {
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
        Ok(Outcome::Offload(Offload::new(
            "Worktree cleanup timed out",
            CLEAN_TIMEOUT,
            move || {
                worktrees.with(|port| {
                    port.clean(&repository, Path::new(&worktree.path), &worktree.branch)
                })
            },
            move |core, outcome| {
                core.persist_clean_result(&connection, &raw, Some(&task), outcome?)
                    .map(Outcome::Reply)
            },
        )))
    }

    fn active_worktree_refusal(&self, task: &soyeht_protocol::Task) -> Option<&'static str> {
        if task.state == TaskState::InProgress {
            return Some("Task is still in progress");
        }
        let pane_open = task.owner_pane_id.as_deref().is_some_and(|pane_id| {
            self.panes
                .get(pane_id)
                .is_some_and(|pane| !pane.stored.closed)
        });
        if pane_open {
            return Some("Task pane is still open");
        }
        None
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
}
