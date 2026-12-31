//! A dispatch that cannot get its worktree, or whose pane cannot get its harness because the program
//! cannot be found or read.
//!
//! The job of that step tries again at growing intervals, a bounded number of times, as a pane
//! whose process does not start does (`spawn_retry`). Nobody waits for that job, so the failure goes
//! where the person looks: the first one is a comment on the task, a repeat of the request that made
//! the dispatch is answered with the last one, and when the tries are used up the task loses its
//! owner and goes back to the list, with the reason. A pane that loses three tasks in a row like this
//! has its loop ended, so it does not take the same task for ever. A pane the dispatch made for the task
//! and that never ran closes with it: it has no folder to work in and nobody asked for it alone.

use super::unowned;
use crate::{
    agents::Changes,
    core::Core,
    errors::{self, Error, Result},
    ports::StorePort,
    spawn_retry::Pending,
    tasks::{api, looping, notices},
};
use serde_json::json;
use soyeht_protocol::{RpcError, Task};
use soyeht_store::tasks::DispatchCheckpoint;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Arc, Mutex},
};
use uuid::Uuid;

/// The settled result of an in-flight worktree job, shared with any request waiting for it.
pub(super) type WorktreeOutcome = Arc<Mutex<Option<std::result::Result<(), RpcError>>>>;

#[derive(Default)]
pub(crate) struct DispatchRetries {
    /// The dispatches that wait to try again, by workspace and task.
    pub(super) waiting: BTreeMap<(String, String), Waiting>,
    /// How many tasks each pane lost, one after the other, because it could not start for them. It
    /// ends the loop of the pane (`looping::end_after_lost_tasks`).
    pub(super) lost: BTreeMap<String, u32>,
    /// Worktree jobs running off the Core lock, by workspace, task and attempt.
    in_flight: BTreeMap<(String, String, u32), WorktreeOutcome>,
    /// Worktree cleanups running off the Core lock, by workspace and task.
    cleaning: BTreeSet<(String, String)>,
}

/// A dispatch that waits to try again: which step, for which claim of its task, and the last failure.
pub(super) struct Waiting {
    step: Step,
    attempt: u32,
    pending: Pending,
    error: RpcError,
}

impl Waiting {
    fn is_for(&self, step: Step, task: &Task) -> bool {
        self.step == step && self.attempt == task.current_attempt
    }
}

impl DispatchRetries {
    /// Whether `step` of `task` may be tried now, and how its last try for this claim ended.
    pub(super) fn last(&self, step: Step, task: &Task, now: i64) -> (bool, Result<()>) {
        self.waiting
            .get(&key(task))
            .filter(|waiting| waiting.is_for(step, task))
            .map_or((true, Ok(())), |waiting| {
                let failed = Error::RecordedRpc(waiting.error.clone());
                (waiting.pending.is_due(now), Err(failed))
            })
    }

    /// The claim `claimed` waits for `step` no more. What the task waits after since then stays.
    fn done(&mut self, step: Step, claimed: &Task) {
        let key = key(claimed);
        if self
            .waiting
            .get(&key)
            .is_some_and(|waiting| waiting.is_for(step, claimed))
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

    pub(super) fn track_in_flight(&mut self, task: &Task, outcome: WorktreeOutcome) {
        self.in_flight.insert(attempt_key(task), outcome);
    }

    pub(super) fn in_flight(&self, task: &Task) -> Option<WorktreeOutcome> {
        self.in_flight.get(&attempt_key(task)).cloned()
    }

    pub(super) fn clear_in_flight(&mut self, task: &Task) {
        self.in_flight.remove(&attempt_key(task));
    }

    pub(in crate::tasks) fn begin_clean(&mut self, workspace: &str, task_id: &str) {
        self.cleaning.insert((workspace.into(), task_id.into()));
    }

    pub(in crate::tasks) fn end_clean(&mut self, workspace: &str, task_id: &str) {
        self.cleaning.remove(&(workspace.into(), task_id.into()));
    }

    pub(in crate::tasks) fn is_cleaning(&self, workspace: &str, task_id: &str) -> bool {
        self.cleaning
            .contains(&(workspace.to_owned(), task_id.to_owned()))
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

fn attempt_key(task: &Task) -> (String, String, u32) {
    (
        task.workspace_id.clone(),
        task.task_id.clone(),
        task.current_attempt,
    )
}

/// What a dispatch needs before its first prompt, each made by a job of its own.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Step {
    /// The worktree of the task (`worktree_step`).
    Worktree,
    /// The harness of a pane that has to start, or be made, again (`pane::read_harness`).
    Pane,
}

impl Step {
    /// The stage a dispatch that waits for this step is in, and what is said when it fails.
    fn names(self) -> (&'static str, &'static str, &'static str) {
        match self {
            Self::Worktree => ("reserved", "worktree", "could not be made"),
            Self::Pane => ("worktree_created", "pane", "could not start"),
        }
    }

    /// The job of this step for `task`: one for each time the task is claimed.
    pub(super) fn job(self, task: &Task) -> String {
        let step = match self {
            Self::Worktree => "task_dispatch",
            Self::Pane => "task_harness",
        };
        format!(
            "{step}:{}:{}:{}",
            task.workspace_id, task.task_id, task.current_attempt
        )
    }

    /// The checkpoint of a dispatch that waits for this step.
    pub(super) fn waiting(
        self,
        core: &Core,
        workspace: &str,
        task_id: &str,
    ) -> Result<Option<DispatchCheckpoint>> {
        let checkpoint = core
            .store
            .dispatch_checkpoint(workspace, task_id)
            .map_err(errors::storage)?;
        Ok(checkpoint.filter(|checkpoint| checkpoint.stage == self.names().0))
    }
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
    retries.last(Step::Pane, &task, core.now_ms()).1
}

/// The step succeeded for the claim `claimed`.
pub(super) fn succeeded(core: &mut Core, step: Step, claimed: &Task) {
    let retries = &mut core.supervisor_retry.dispatch_retries;
    retries.done(step, claimed);
}

/// Settles one failed try of `step` for the claim `claimed`, and gives back the failure as a client
/// is told of it. A failure that every pane shares (storage, the supervisor), or one after the
/// dispatch went on, is the job's own and comes back as the error; after the last, nothing waits.
pub(super) fn failed(
    core: &mut Core,
    step: Step,
    claimed: &Task,
    error: Error,
) -> Result<RpcError> {
    let (workspace, task_id) = (&claimed.workspace_id, &claimed.task_id);
    let Some(checkpoint) = step.waiting(core, workspace, task_id)? else {
        core.supervisor_retry.dispatch_retries.done(step, claimed);
        return Err(error);
    };
    if errors::agent_poll_failure_is_global(&error) {
        return Err(error);
    }
    let hopeless = error.unstartable_reason().is_some();
    let error = errors::wire(error);
    let task = api::task(&core.store, workspace, task_id)?;
    let same = task.owner_pane_id == claimed.owner_pane_id
        && task.current_attempt == claimed.current_attempt;
    let Some(pane) = task.owner_pane_id.clone().filter(|_| same) else {
        // The task was taken back: nobody waits for this step any more.
        core.supervisor_retry.dispatch_retries.done(step, claimed);
        return Ok(error);
    };
    let now = core.now_ms();
    let retries = &mut core.supervisor_retry.dispatch_retries;
    let (_, what, failed) = step.names();
    let (due, last) = retries.last(step, claimed, now);
    let first = last.is_ok();
    if first {
        let waiting = Waiting {
            step,
            attempt: claimed.current_attempt,
            pending: Pending::new(now),
            error: error.clone(),
        };
        retries.waiting.insert(key(claimed), waiting);
    }
    // A repeat of the request may try before its time: that is not one of the tries.
    let more = retries
        .waiting
        .get_mut(&key(claimed))
        .is_some_and(|waiting| {
            waiting.error.clone_from(&error);
            !due || waiting.pending.failed(now)
        });
    if !due {
        return Ok(error);
    }
    if more && !hopeless {
        if first {
            let text = format!(
                "The {what} of this task {failed}: {}. It is tried again.",
                error.message
            );
            notices::comment(core, &task, &text)?;
        }
        return Ok(error);
    }
    // If the task cannot be given back now, the entry stays and is due again after its pause: that try,
    // whatever becomes of the step, settles it.
    let reason = format!("returned: its {what} {failed}: {}", error.message);
    release(core, &pane, &reason)?;
    unowned::end(core, workspace, task_id, &pane, checkpoint)?;
    Ok(error)
}

/// Takes its task from `pane`, for `reason`. A pane that was made for the task and never ran closes
/// with it; any other is only left without the task.
fn release(core: &mut Core, pane: &str, reason: &str) -> Result<()> {
    if made_for_the_task(core, pane)? {
        return core.close_agent(pane, reason, None).map(drop);
    }
    // The pane of a dispatch may be gone; there is no loop of it to end.
    let lost = if core.panes.contains_key(pane) {
        let retries = &mut core.supervisor_retry.dispatch_retries;
        retries.count_lost_task(pane)
    } else {
        0
    };
    let ended = looping::end_after_lost_tasks(core, pane, lost)?;
    if let Some(loss) = core.task_owner_loss(pane, reason)? {
        if let Some(ended) = ended {
            let saved = core.pane(pane)?.stored.clone();
            let mut state = core.agent_state(pane)?;
            let mut changes = Changes {
                events: vec![ended.ended()],
                task_owner_loss: Some(loss),
                task_loop: Some(ended),
                ..Changes::default()
            };
            looping::put_stopped_notice(
                pane,
                &mut state,
                saved.pane.generation,
                "The loop stopped: three tasks in a row could not start.".into(),
                &mut changes,
            )?;
            core.commit_agent(saved, state, changes, None, json!({}))?;
            return Ok(());
        }
        let mutation = StorePort::mutate(
            &mut core.store,
            "engine-dispatch",
            &Uuid::new_v4().to_string(),
            "task-pane-not-started",
            |change| {
                loss.persist(change)?;
                Ok((json!({}), loss.events()))
            },
        )
        .map_err(errors::storage)?;
        core.publish(&mutation.events)?;
    }
    Ok(())
}

/// Whether `task.dispatch` made `pane` and it did nothing since: it has no process or session, and no
/// message was ever written or waits in it. A pane that takes a task by itself does so in a turn.
pub(super) fn made_for_the_task(core: &Core, pane: &str) -> Result<bool> {
    let Some(running) = core.panes.get(pane) else {
        return Ok(false);
    };
    let state = core.agent_state(pane)?;
    Ok(running.stored.instance_id.is_none()
        && state.session_id.is_none()
        && state.next_message_seq == 0
        && state.queue.is_empty())
}
