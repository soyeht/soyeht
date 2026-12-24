//! A dispatch whose pane cannot get its harness, because the program cannot be found or read.
//!
//! The job that reads it tries again at growing intervals, a bounded number of times, as a pane
//! whose process does not start does (`spawn_retry`). Nobody waits for that job, so the failure goes
//! where the person looks: the first one is a comment on the task, a repeat of the request that made
//! the dispatch is answered with the last one, and when the tries are used up the task loses its
//! owner and goes back to the list, with the reason. A pane that loses three tasks in a row like this
//! has its loop ended, so it does not take the same task for ever.

use super::unowned;
use crate::{
    core::Core,
    errors::{self, Result},
    ports::StorePort,
    spawn_retry::Pending,
    tasks::{api, looping, notices},
};
use serde_json::json;
use soyeht_protocol::{RpcError, Task};
use soyeht_store::tasks::DispatchCheckpoint;
use std::collections::BTreeMap;
use uuid::Uuid;

#[derive(Default)]
pub(crate) struct DispatchRetries {
    /// The dispatches that wait to try again, by workspace and task.
    pub(super) waiting: BTreeMap<(String, String), Waiting>,
    /// How many tasks each pane lost, one after the other, because it could not start for them. It
    /// ends the loop of the pane (`looping::end_after_lost_tasks`).
    pub(super) lost: BTreeMap<String, u32>,
}

/// A dispatch that waits to try again: for which claim of its task, and its last failure.
pub(super) struct Waiting {
    attempt: u32,
    pending: Pending,
    error: RpcError,
}

impl DispatchRetries {
    /// Whether the job of `task` may try now, and how its last try for this claim ended.
    pub(super) fn last(&self, task: &Task, now: i64) -> (bool, Result<()>) {
        self.waiting
            .get(&key(task))
            .filter(|waiting| waiting.attempt == task.current_attempt)
            .map_or((true, Ok(())), |waiting| {
                let failed = errors::Error::RecordedRpc(waiting.error.clone());
                (waiting.pending.is_due(now), Err(failed))
            })
    }

    /// The claim `claimed` waits no more. What a later claim of the task waits after stays.
    fn done(&mut self, claimed: &Task) {
        let key = key(claimed);
        if self
            .waiting
            .get(&key)
            .is_some_and(|waiting| waiting.attempt == claimed.current_attempt)
        {
            self.waiting.remove(&key);
        }
    }

    /// The dispatch of the task ended, so nothing waits to be tried for it.
    pub(super) fn ended(&mut self, workspace: &str, task_id: &str) {
        self.waiting.remove(&(workspace.into(), task_id.into()));
    }

    /// The pane started, closed or had its loop set again: what it lost before does not count any
    /// more.
    pub(crate) fn forget_lost_tasks(&mut self, pane: &str) {
        self.lost.remove(pane);
    }

    /// One more task that `pane` lost; how many in a row that makes.
    fn count_lost_task(&mut self, pane: &str) -> u32 {
        let lost = self.lost.entry(pane.to_owned()).or_default();
        *lost = lost.saturating_add(1);
        *lost
    }
}

fn key(task: &Task) -> (String, String) {
    (task.workspace_id.clone(), task.task_id.clone())
}

/// The job that reads the harness for `task`: one for each time the task is claimed.
pub(super) fn job(task: &Task) -> String {
    format!(
        "task_harness:{}:{}:{}",
        task.workspace_id, task.task_id, task.current_attempt
    )
}

/// The checkpoint of a dispatch that has its worktree and waits for its pane.
pub(super) fn waiting(
    core: &Core,
    workspace: &str,
    task_id: &str,
) -> Result<Option<DispatchCheckpoint>> {
    let checkpoint = core
        .store
        .dispatch_checkpoint(workspace, task_id)
        .map_err(errors::storage)?;
    Ok(checkpoint.filter(|checkpoint| checkpoint.stage == "worktree_created"))
}

/// The pane started for its task, so what its loop lost before does not count any more.
pub(super) fn started(core: &mut Core, pane: &str) {
    let retries = &mut core.supervisor_retry.dispatch_retries;
    retries.forget_lost_tasks(pane);
}

/// The failure the dispatch of the task waits after, if it waits after one. The rows are not looked at
/// while their poll rests, so a repeat of the request asks here.
pub(super) fn failure(core: &Core, workspace: &str, task_id: &str) -> Result<()> {
    let task = api::task(&core.store, workspace, task_id)?;
    let retries = &core.supervisor_retry.dispatch_retries;
    retries.last(&task, core.now_ms()).1
}

/// Settles one try of the job for the claim `claimed`. A failure that every pane shares (storage,
/// the supervisor), or one after the pane has started, is the job's own and says nothing of the
/// harness: the claim then waits after nothing.
pub(super) fn settle(core: &mut Core, claimed: &Task, result: Result<()>) -> Result<()> {
    let Err(error) = result else {
        core.supervisor_retry.dispatch_retries.done(claimed);
        return Ok(());
    };
    let (workspace, task_id) = (&claimed.workspace_id, &claimed.task_id);
    let Some(checkpoint) = waiting(core, workspace, task_id)? else {
        core.supervisor_retry.dispatch_retries.done(claimed);
        return Err(error);
    };
    if errors::agent_poll_failure_is_global(&error) {
        return Err(error);
    }
    let task = api::task(&core.store, workspace, task_id)?;
    let same = task.owner_pane_id == claimed.owner_pane_id
        && task.current_attempt == claimed.current_attempt;
    let Some(pane) = task.owner_pane_id.clone().filter(|_| same) else {
        // The task was taken back: nobody waits for this harness any more.
        core.supervisor_retry.dispatch_retries.done(claimed);
        return Ok(());
    };
    let hopeless = error.unstartable_reason().is_some();
    let error = errors::wire(error);
    let now = core.now_ms();
    let retries = &mut core.supervisor_retry.dispatch_retries;
    let first = retries.last(claimed, now).1.is_ok();
    if first {
        let attempt = claimed.current_attempt;
        let (pending, error) = (Pending::new(now), error.clone());
        retries.waiting.insert(
            key(claimed),
            Waiting {
                attempt,
                pending,
                error,
            },
        );
    }
    let more = retries
        .waiting
        .get_mut(&key(claimed))
        .is_some_and(|waiting| {
            waiting.error.clone_from(&error);
            waiting.pending.failed(now)
        });
    if more && !hopeless {
        if first {
            let text = format!(
                "The pane of this task could not start: {}. It is tried again.",
                error.message
            );
            notices::comment(core, &task, &text)?;
        }
        return Ok(());
    }
    // The pane of a dispatch may be gone; there is no loop of it to end.
    let lost = if core.panes.contains_key(&pane) {
        retries.count_lost_task(&pane)
    } else {
        0
    };
    let reason = format!("returned: its pane could not start: {}", error.message);
    let ended = looping::end_after_lost_tasks(core, &pane, lost)?;
    if let Some(loss) = core.task_owner_loss(&pane, &reason)? {
        let mutation = StorePort::mutate(
            &mut core.store,
            "engine-dispatch",
            &Uuid::new_v4().to_string(),
            "task-pane-not-started",
            |change| {
                loss.persist(change)?;
                let mut events = loss.events();
                if let Some(ended) = &ended {
                    ended.persist(change)?;
                    events.push(ended.ended());
                }
                Ok((json!({}), events))
            },
        )
        .map_err(errors::storage)?;
        core.publish(&mutation.events)?;
    }
    unowned::end(core, workspace, task_id, &pane, checkpoint)
}
