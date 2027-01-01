//! Durable routing from task reservation to an agent pane.

use super::{
    api::parameters, dispatch_checks::preflight, events, looping, next_version, poll_once, worktree,
};
use crate::{
    agents::{
        Changes,
        mode_ceiling::ModeCeiling,
        preparation::prepare_harness,
        registry::{self, PreparedHarness},
        state::State,
        subagents,
    },
    core::Core,
    dispatch::Outcome,
    errors::{self, Result},
    model::{self, RunningPane},
    offload::Offload,
    panes::persist_new_pane,
    ports::StorePort,
};
use serde_json::{Value, json};
use soyeht_protocol::{
    Actor, PaneState, PromptOrigin, Role, Task, TaskDispatchParams, TaskExecutor, TaskMove,
    TaskNextParams, TaskState, TaskWorktree, method,
};
use soyeht_store::{
    database::Change,
    tasks::{DispatchCheckpoint, TaskReservation},
};
use std::{
    path::{Path, PathBuf},
    time::Duration,
};
use uuid::Uuid;

/// The executor a dispatch reserves: its preset, its pane, who dispatched it and the mode
/// ceiling that dispatcher puts on the pane.
struct NewExecutor {
    preset: TaskExecutor,
    harness: PreparedHarness,
    pane_id: String,
    actor: String,
    ceiling: Option<ModeCeiling>,
}

/// A `wt list` and a `wt switch`, plus a wait behind other `wt` users.
const WORKTREE_TIMEOUT: Duration = Duration::from_secs(300);

pub(crate) struct TaskDispatchChange {
    workspace_id: String,
    task_id: String,
    task: Option<(u32, Task)>,
    checkpoint: DispatchCheckpoint,
}

impl TaskDispatchChange {
    pub(crate) fn persist(&self, change: &Change<'_>) -> soyeht_store::Result<()> {
        if let Some((expected_version, updated)) = &self.task {
            change.replace_task(updated, *expected_version)?;
        }
        change.save_dispatch_checkpoint(&self.workspace_id, &self.task_id, &self.checkpoint)
    }
}

fn opened_checkpoint(checkpoint: &DispatchCheckpoint) -> DispatchCheckpoint {
    DispatchCheckpoint {
        stage: "pane_opened".into(),
        ..checkpoint.clone()
    }
}

fn pane_opened_change(task: &Task, checkpoint: &DispatchCheckpoint) -> TaskDispatchChange {
    TaskDispatchChange {
        workspace_id: task.workspace_id.clone(),
        task_id: task.task_id.clone(),
        task: None,
        checkpoint: opened_checkpoint(checkpoint),
    }
}

impl Core {
    /// `task.dispatch`. The program of the harness is read off the lock (`prepare_harness`) once the
    /// checks allow the dispatch, and the request is then judged again with it.
    pub(crate) fn task_dispatch(&mut self, connection: &str, raw: &Value) -> Result<Outcome> {
        self.dispatch_with(connection, raw, None)
    }

    fn dispatch_with(
        &mut self,
        connection: &str,
        raw: &Value,
        harness: Option<PreparedHarness>,
    ) -> Result<Outcome> {
        let params: TaskDispatchParams = parameters(raw)?;
        if let Some(result) = self.repeated_mutation(connection, method::TASK_DISPATCH, raw)? {
            return self.continue_dispatch(&params.workspace_id, &params.task_id, result);
        }
        let actor = self.task_actor(connection)?;
        require_dispatch_role(&actor)?;
        let current = super::api::task(&self.store, &params.workspace_id, &params.task_id)?;
        let (preset, ceiling) = preflight(self, &actor, &current, &params.preset)?;
        let Some(harness) = harness else {
            let id = required_harness(&preset)?.to_owned();
            return Ok(prepare_harness(
                self,
                connection,
                method::TASK_DISPATCH,
                raw,
                move |directory| registry::prepare(directory, &id),
                |core, connection, raw, harness| core.dispatch_with(connection, raw, Some(harness)),
            ));
        };
        // The chief's call counts once it passed every check that needs no process.
        if let (Role::Chief, Some(chief)) = (&actor.role, actor.pane_id.as_deref()) {
            crate::agents::chief_panes::admit(self, chief, &params.workspace_id)?;
        }
        let pane_id = Uuid::new_v4().to_string();
        let actor_name = self.actor_name(&actor)?;
        let result = self.reserve_selected(
            connection,
            raw,
            current,
            NewExecutor {
                preset,
                harness,
                pane_id,
                actor: actor_name,
                ceiling,
            },
        )?;
        self.continue_dispatch(&params.workspace_id, &params.task_id, result)
    }

    /// Creates this task's worktree off the Core lock when it still needs
    /// one (ADR 0079), then advances the dispatches under the lock and
    /// answers with `result`. A failure of this task's own row (its worktree, pane, session
    /// or prompt) reaches the caller; the other rows are advanced too, and one that cannot
    /// advance is logged and does not fail this call. No link to the supervisor is not a failure:
    /// the reservation is durable and the pane starts when the link is back. While the pane waits to
    /// be tried again, the caller gets the failure of its last try (`retry`).
    fn continue_dispatch(
        &mut self,
        workspace: &str,
        task_id: &str,
        result: Value,
    ) -> Result<Outcome> {
        let Some(request) = worktree_step::request(self, workspace, task_id)? else {
            self.advance_dispatches_for(workspace, task_id)?;
            retry::failure(self, workspace, task_id)?;
            return self.reply_with_current_task(workspace, task_id, result);
        };
        let claimed = super::api::task(&self.store, workspace, task_id)?;
        let (done, outcome) = worktree_step::start(self, &claimed, request)?;
        Ok(Outcome::Offload(Offload::new(
            "Task worktree creation timed out",
            WORKTREE_TIMEOUT,
            move || Ok(done.map(|done| done.wait(WORKTREE_TIMEOUT))),
            move |core, _| {
                core.apply_background();
                worktree_step::outcome(&outcome)?;
                core.advance_dispatches_for(&claimed.workspace_id, &claimed.task_id)?;
                retry::failure(core, &claimed.workspace_id, &claimed.task_id)?;
                core.reply_with_current_task(&claimed.workspace_id, &claimed.task_id, result)
            },
        )))
    }

    fn reply_with_current_task(
        &self,
        workspace: &str,
        task_id: &str,
        mut result: Value,
    ) -> Result<Outcome> {
        if let Some(slot) = result.get_mut("task") {
            let current = super::api::task(&self.store, workspace, task_id)?;
            *slot = serde_json::to_value(current)
                .map_err(|_| errors::internal("Task dispatch result could not be encoded"))?;
        }
        Ok(Outcome::Reply(result))
    }

    pub(crate) fn task_next(&mut self, connection: &str, raw: &Value) -> Result<Value> {
        if let Some(result) = self.repeated_mutation(connection, method::TASK_NEXT, raw)? {
            return Ok(result);
        }
        let params: TaskNextParams = parameters(raw)?;
        let actor = self.task_actor(connection)?;
        let pane_id = validate_next_caller(self, &actor, &params)?;
        let state = self.agent_state(&pane_id)?;
        let harness = state.launch.id.clone();
        let model = selected_option(&state, "model").unwrap_or_default();
        let workspace = params.workspace_id.clone();
        let timestamp = self.timestamp();
        let loop_context = self.task_next_loop(&pane_id)?;
        let stopped_state = loop_context
            .as_ref()
            .and_then(looping::TaskNextLoop::stopped_state);
        let branch_pane = pane_id.clone();
        let actor_name = self.actor_name(&actor)?;
        let mutation = self.mutate(connection, method::TASK_NEXT, raw, move |change| {
            let Some(task) =
                change.reserve_next_task(&workspace, &branch_pane, &harness, &model, &timestamp)?
            else {
                let events = looping::record_task_next(change, loop_context.as_ref(), true)?;
                return Ok((json!({"empty":true,"willRestartSession":false}), events));
            };
            let events = looping::record_task_next(change, loop_context.as_ref(), false)?;
            let movement = claimed_move(actor_name, TaskState::Todo, &timestamp);
            change.insert_move(&workspace, &task.task_id, &movement)?;
            change.save_dispatch_checkpoint(
                &workspace,
                &task.task_id,
                &reserved_checkpoint(&branch_pane, &task),
            )?;
            Ok((
                json!({"task":task,"empty":false,"willRestartSession":true}),
                events,
            ))
        })?;
        if !mutation.repeated
            && mutation.result["empty"] == true
            && let Some(state) = stopped_state
        {
            self.replace_agent_state(&pane_id, state)?;
        }
        Ok(mutation.result)
    }

    fn reserve_selected(
        &mut self,
        connection: &str,
        raw: &Value,
        current: Task,
        executor: NewExecutor,
    ) -> Result<Value> {
        let NewExecutor {
            preset,
            harness: prepared,
            pane_id,
            actor,
            ceiling,
        } = executor;
        let workspace = current.workspace_id.clone();
        let task_id = current.task_id.clone();
        let prior_state = current.state.clone();
        let timestamp = self.timestamp();
        let harness = required_harness(&preset)?.to_owned();
        let model = preset.model.clone().unwrap_or_default();
        let repository = PathBuf::from(model::workspace(&self.store, &workspace)?.path);
        let prepared = pane::prepare(
            self,
            &current,
            &pane_id,
            repository
                .to_str()
                .ok_or_else(|| errors::invalid("Workspace path must be UTF-8"))?,
            &preset,
            prepared,
            ceiling,
        )?;
        let saved = prepared.0.clone();
        let state = prepared.1.clone();
        let reserved_pane = pane_id.clone();
        let created = model::pane_created(&saved.pane)?;
        let mutation = self.mutate(connection, method::TASK_DISPATCH, raw, move |change| {
            persist_new_pane(change, &saved, Some(&state))?;
            let task = change.reserve_task(
                &workspace,
                &task_id,
                &preset,
                &TaskReservation {
                    pane_id: &reserved_pane,
                    harness: &harness,
                    model: &model,
                    started_at: &timestamp,
                },
            )?;
            let movement = claimed_move(actor, prior_state, &timestamp);
            change.insert_move(&workspace, &task_id, &movement)?;
            change.save_dispatch_checkpoint(
                &workspace,
                &task_id,
                &reserved_checkpoint(&reserved_pane, &task),
            )?;
            Ok((
                json!({"task":task,"paneId":reserved_pane,"attempt":task.current_attempt,"resumed":false}),
                vec![created, events::updated(&task), events::phrase_changed(&task)],
            ))
        })?;
        if !mutation.repeated {
            self.panes.insert(
                prepared.0.pane.pane_id.clone(),
                RunningPane {
                    stored: prepared.0,
                    screen: prepared.2,
                },
            );
            self.agents.track(pane_id.clone(), prepared.1);
        }
        Ok(mutation.result)
    }

    pub(crate) fn advance_task_dispatches(&mut self) -> Result<()> {
        poll_once(self, "task_dispatches", |core| {
            Ok(!core.advance_dispatch_checkpoints(None)?)
        })
    }

    /// Advances every dispatch like a tick and answers with the failure of the row of
    /// `workspace` and `task_id`, if it has one: the caller asked for that row.
    fn advance_dispatches_for(&mut self, workspace: &str, task_id: &str) -> Result<()> {
        self.advance_dispatch_checkpoints(Some((workspace, task_id)))
            .map(|_| ())
    }

    /// Advances the dispatch rows, and says whether one still waits: `Ok(false)` when every row
    /// was done. The failure is the one of the caller's own row, if it has one.
    fn advance_dispatch_checkpoints(&mut self, own: Option<(&str, &str)>) -> Result<bool> {
        let pending = self.store.dispatch_checkpoints().map_err(errors::storage)?;
        let mut waiting = false;
        let mut own_failure = None;
        for (workspace, task, checkpoint) in pending {
            if checkpoint.stage != "prompt_accepted" {
                waiting = true;
                // A row that cannot advance is logged under its own key and the others go on.
                let advanced = self.advance_task_dispatch(&workspace, &task, checkpoint, None);
                self.background
                    .report(&format!("task_dispatch_row:{workspace}:{task}"), &advanced);
                if let Err(error) = advanced
                    && own == Some((workspace.as_str(), task.as_str()))
                {
                    own_failure = Some(error);
                }
            }
        }
        own_failure.map_or(Ok(waiting), Err)
    }

    /// Takes the dispatch as far as it goes now. `harness` is what the pane it needs was prepared
    /// with, off the lock; without it, a pane that needs one is left for the job that reads it.
    fn advance_task_dispatch(
        &mut self,
        workspace: &str,
        task_id: &str,
        mut checkpoint: DispatchCheckpoint,
        harness: Option<PreparedHarness>,
    ) -> Result<()> {
        let task = super::api::task(&self.store, workspace, task_id)?;
        let pane_id = checkpoint
            .pane_id
            .clone()
            .ok_or_else(|| errors::internal("Dispatch checkpoint has no pane"))?;
        if task.owner_pane_id.as_ref() != Some(&pane_id) {
            return unowned::end(self, workspace, task_id, &pane_id, checkpoint);
        }
        if checkpoint.stage == "reserved" {
            return worktree_step::prepare(self, &task);
        }
        if checkpoint.stage == "worktree_created" {
            if self.ptyd.is_none() {
                // The engine has just started, or is connecting again. The row waits as it is: the
                // reconciliation of the new link leaves its pane alone, and the tick goes on.
                return Ok(());
            }
            if !self.ensure_task_pane(&task, &pane_id, &checkpoint, harness)? {
                return Ok(());
            }
            retry::started(self, &pane_id);
            checkpoint.stage = "pane_opened".into();
        }
        if checkpoint.stage == "pane_opened" {
            self.accept_task_prompt(task, checkpoint)?;
        }
        Ok(())
    }
}

fn require_dispatch_role(actor: &Actor) -> Result<()> {
    if matches!(
        actor.role,
        Role::HumanLocal | Role::HumanDevice | Role::Chief
    ) {
        Ok(())
    } else {
        Err(errors::forbidden_role(
            "Executor agents cannot dispatch tasks",
        ))
    }
}

fn validate_next_caller(core: &Core, actor: &Actor, params: &TaskNextParams) -> Result<String> {
    if actor.role != Role::Agent || actor.pane_id.as_deref() != Some(&params.pane_id) {
        return Err(errors::forbidden_role(
            "task.next requires the bound executor pane",
        ));
    }
    let pane = core
        .panes
        .get(&params.pane_id)
        .filter(|pane| !pane.stored.closed)
        .ok_or_else(|| errors::stale_attempt("Executor pane is unavailable"))?;
    let state = core.agent_state(&params.pane_id)?;
    if pane.stored.pane.workspace_id != params.workspace_id
        || pane.stored.pane.generation != params.session_generation
        || state.active.is_none()
        || state.operation.is_some()
    {
        return Err(errors::stale_attempt(
            "task.next does not belong to the active turn",
        ));
    }
    if core
        .store
        .active_task_for_pane(&params.pane_id)
        .map_err(errors::storage)?
        .is_some()
    {
        return Err(errors::task_has_owner("Pane already owns an active task"));
    }
    Ok(params.pane_id.clone())
}

fn claimed_move(actor: String, from: TaskState, at: &str) -> TaskMove {
    TaskMove {
        actor,
        from,
        to: TaskState::InProgress,
        reason: "Task claimed".into(),
        at: at.into(),
    }
}

fn reserved_checkpoint(pane: &str, task: &Task) -> DispatchCheckpoint {
    let branch = task
        .worktree
        .as_ref()
        .map(|worktree| worktree.branch.clone())
        .unwrap_or_else(|| worktree::task_branch(&task.workspace_id, &task.task_id));
    DispatchCheckpoint {
        stage: "reserved".into(),
        worktree_path: None,
        branch: Some(branch),
        pane_id: Some(pane.into()),
    }
}

pub(super) fn required_harness(preset: &TaskExecutor) -> Result<&str> {
    preset
        .harness
        .as_deref()
        .ok_or_else(|| errors::harness_unavailable("Task preset has no configured harness"))
}

fn selected_option(state: &State, name: &str) -> Option<String> {
    crate::agents::configuration::requested_option(&state.options, name).and_then(|option| {
        match &option.current_value {
            soyeht_protocol::ConfigValue::V0(value) => Some(value.clone()),
            _ => None,
        }
    })
}

impl Core {
    /// The permission mode a new task pane requests: the preset's, else the harness's default.
    pub(super) fn new_pane_mode(&self, preset: &TaskExecutor) -> Result<Option<String>> {
        match &preset.permission_mode {
            Some(mode) => Ok(Some(mode.clone())),
            None => crate::settings::default_agent_mode(&self.store, required_harness(preset)?),
        }
    }

    pub(super) fn resolve_new_preset(&self, requested: &TaskExecutor) -> Result<TaskExecutor> {
        let mut preset = requested.clone();
        if preset.harness.is_none() {
            preset.harness = crate::agents::registry::entries(&self.directory)?
                .into_iter()
                .next()
                .map(|entry| entry.id);
        }
        let _ = required_harness(&preset)?;
        preset.workspace_default = false;
        Ok(preset)
    }

    fn effective_task_preset(&self, task: &Task, pane: Option<&str>) -> Result<TaskExecutor> {
        let requested = task.executor.clone().unwrap_or(TaskExecutor {
            workspace_default: true,
            harness: None,
            model: None,
            effort: None,
            permission_mode: None,
        });
        if !requested.workspace_default && requested.harness.is_some() {
            return Ok(requested);
        }
        if let Some(pane) = pane {
            let state = self.agent_state(pane)?;
            let harness = state.launch.id.clone();
            let model = requested.model.or_else(|| selected_option(&state, "model"));
            let effort = requested
                .effort
                .or_else(|| selected_option(&state, "effort"));
            return Ok(TaskExecutor {
                workspace_default: false,
                harness: Some(harness),
                model,
                effort,
                permission_mode: requested.permission_mode.or(state.mode),
            });
        }
        self.resolve_new_preset(&requested)
    }

    fn ensure_task_pane(
        &mut self,
        task: &Task,
        pane_id: &str,
        checkpoint: &DispatchCheckpoint,
        harness: Option<PreparedHarness>,
    ) -> Result<bool> {
        let cwd = checkpoint
            .worktree_path
            .as_deref()
            .ok_or_else(|| errors::internal("Dispatch checkpoint has no worktree"))?;
        if self.panes.contains_key(pane_id) {
            if self.pane(pane_id)?.stored.instance_id.is_none()
                && self.agent_state(pane_id)?.session_id.is_none()
            {
                self.start_reserved_task_pane(task, pane_id, cwd, checkpoint)?;
                return Ok(true);
            }
            return self.restart_task_pane(task, pane_id, cwd, checkpoint, harness);
        }
        let preset = self.effective_task_preset(task, None)?;
        let Some(harness) = harness else {
            pane::read_harness(self, task, required_harness(&preset)?)?;
            return Ok(false);
        };
        let prepared = pane::prepare(self, task, pane_id, cwd, &preset, harness, None)?;
        let saved = prepared.0.clone();
        let state = prepared.1.clone();
        let screen = prepared.2;
        let key = format!(
            "open:{}:{}:{}",
            task.workspace_id, task.task_id, task.current_attempt
        );
        let created = model::pane_created(&saved.pane)?;
        let opened = opened_checkpoint(checkpoint);
        let mutation = StorePort::mutate(
            &mut self.store,
            "engine-dispatch",
            &key,
            "task-pane-open",
            |change| {
                persist_new_pane(change, &saved, Some(&state))?;
                change.save_dispatch_checkpoint(&task.workspace_id, &task.task_id, &opened)?;
                Ok((json!({}), vec![created]))
            },
        )
        .map_err(errors::storage)?;
        self.publish(&mutation.events)?;
        self.panes.insert(
            pane_id.into(),
            RunningPane {
                stored: saved,
                screen,
            },
        );
        self.agents.track(pane_id.into(), state);
        let begun = self.spawn(pane_id);
        self.spawn_begun(pane_id, begun);
        Ok(true)
    }

    fn start_reserved_task_pane(
        &mut self,
        task: &Task,
        pane_id: &str,
        cwd: &str,
        checkpoint: &DispatchCheckpoint,
    ) -> Result<()> {
        let mut saved = self
            .panes
            .get(pane_id)
            .ok_or_else(|| errors::internal("Reserved task pane disappeared"))?
            .stored
            .clone();
        let state = self.agent_state(pane_id)?;
        saved.pane.cwd = cwd.into();
        saved.pane.name = task.title.clone();
        saved.pane.state = PaneState::Starting;
        saved.pane.phrase = "Starting task session".into();
        let changes = Changes {
            task_dispatch: Some(pane_opened_change(task, checkpoint)),
            ..Changes::default()
        };
        self.commit_agent(saved, state, changes, None, json!({}))?;
        let begun = self.spawn(pane_id);
        self.spawn_begun(pane_id, begun);
        Ok(())
    }

    fn restart_task_pane(
        &mut self,
        task: &Task,
        pane_id: &str,
        cwd: &str,
        checkpoint: &DispatchCheckpoint,
        harness: Option<PreparedHarness>,
    ) -> Result<bool> {
        let existing = self
            .panes
            .get(pane_id)
            .ok_or_else(|| errors::internal("Task pane disappeared"))?;
        let old_state = self.agent_state(pane_id)?;
        if existing.stored.pane.state != PaneState::Idle
            || old_state.phase != crate::agents::state::Phase::Ready
            || old_state.active.is_some()
            || old_state.session_id.is_none()
        {
            return Ok(false);
        }
        let preset = self.effective_task_preset(task, Some(pane_id))?;
        let id = required_harness(&preset)?;
        let Some(harness) = harness else {
            pane::read_harness(self, task, id)?;
            return Ok(false);
        };
        let (launch, digest) = harness.of(id)?;
        crate::agents::adapter_consent::require(&self.store, &launch, None)?;
        let disconnecting = subagents::any_running(&old_state).then(|| old_state.clone());
        let state = old_state.restart_for_task(launch, digest, &preset)?;
        if state.queue_is_full() {
            // The task's prompt opens the session: the messages that wait run in the old one first.
            return Ok(false);
        }
        let old_instance = existing.stored.instance_id.clone();
        let old_supervisor = existing.stored.supervisor_id.clone();
        let mut saved = existing.stored.clone();
        if let Some(mut disconnecting) = disconnecting {
            let mut disconnect = Changes::default();
            subagents::disconnect_all(&self.store, pane_id, &mut disconnecting, &mut disconnect)?;
            self.commit_agent(saved.clone(), disconnecting, disconnect, None, json!({}))?;
        }
        saved.pane.cwd = cwd.into();
        saved.pane.name = task.title.clone();
        saved.pane.state = PaneState::Starting;
        saved.pane.phrase = "Starting task session".into();
        saved.pane.generation = saved
            .pane
            .generation
            .checked_add(1)
            .ok_or_else(|| errors::internal("Pane generation exhausted"))?;
        saved.pane.pid = None;
        saved.instance_key = Uuid::new_v4().to_string();
        saved.instance_id = None;
        saved.supervisor_id = None;
        saved.sequence_base = self.pane(pane_id)?.screen.next_offset();
        let changes = Changes {
            retire_instance: old_instance.clone().zip(old_supervisor),
            task_dispatch: Some(pane_opened_change(task, checkpoint)),
            ..Changes::default()
        };
        self.commit_agent(saved, state, changes, None, json!({}))?;
        errors::invariant(
            self.agents.get_mut(pane_id),
            "Agent runtime disappeared during task restart",
        )?
        .decoder = soyeht_protocol::ndjson::Decoder::new(0);
        if let Some(instance_id) = &old_instance {
            // The retirement ledger above holds the process until it is closed; the new one
            // starts after the close has been sent, not beside it.
            self.close_process(instance_id);
        }
        let begun = self.spawn_after(pane_id, old_instance.as_deref());
        self.spawn_begun(pane_id, begun);
        Ok(true)
    }

    fn accept_task_prompt(
        &mut self,
        current: Task,
        mut checkpoint: DispatchCheckpoint,
    ) -> Result<()> {
        let pane_id = checkpoint
            .pane_id
            .clone()
            .ok_or_else(|| errors::internal("Dispatch checkpoint has no pane"))?;
        let preset = self.effective_task_preset(&current, Some(&pane_id))?;
        let subitems = self
            .store
            .task_subitems(&current.workspace_id, &current.task_id)
            .map_err(errors::storage)?;
        let comments = self
            .store
            .task_comments(
                &current.workspace_id,
                &current.task_id,
                None,
                // One more than the prompt lists, to know that there are more.
                worktree::PROMPT_COMMENTS as u32 + 1,
            )
            .map_err(errors::storage)?;
        let request = worktree::DispatchRequest {
            repository: Path::new("/"),
            task: &current,
            subitems: &subitems,
            comments: &comments,
            preset,
            pane_id: pane_id.clone(),
        };
        let text = worktree::first_prompt(&request, &checkpoint)?;
        let mut state = self.agent_state(&pane_id)?;
        state.enqueue_identified(
            first_prompt_id(&current),
            text,
            PromptOrigin::Automatic,
            self.timestamp(),
        )?;
        let mut updated = current.clone();
        updated.version = next_version(&updated)?;
        updated.executor = Some(request.preset);
        if updated.worktree.is_none() {
            updated.worktree = Some(TaskWorktree {
                path: checkpoint
                    .worktree_path
                    .clone()
                    .ok_or_else(|| errors::internal("Dispatch checkpoint has no worktree"))?,
                branch: checkpoint
                    .branch
                    .clone()
                    .ok_or_else(|| errors::internal("Dispatch checkpoint has no branch"))?,
            });
        }
        checkpoint.stage = "prompt_accepted".into();
        let movement = self
            .store
            .task_moves(&updated.workspace_id, &updated.task_id)
            .map_err(errors::storage)?
            .into_iter()
            .last()
            .ok_or_else(|| errors::internal("Claimed task has no movement"))?;
        let saved = self
            .panes
            .get(&pane_id)
            .ok_or_else(|| errors::internal("Task pane disappeared"))?
            .stored
            .clone();
        let events = claimed_events(&updated, &movement, &pane_id);
        let changes = Changes {
            events,
            task_dispatch: Some(TaskDispatchChange {
                workspace_id: updated.workspace_id.clone(),
                task_id: updated.task_id.clone(),
                task: Some((current.version, updated)),
                checkpoint,
            }),
            ..Changes::default()
        };
        self.commit_agent(saved, state, changes, None, json!({}))?;
        Ok(())
    }
}

/// The id of the first prompt of the attempt `task` is on.
pub(super) fn first_prompt_id(task: &Task) -> String {
    format!(
        "task:{}:{}:{}",
        task.workspace_id, task.task_id, task.current_attempt
    )
}

fn claimed_events(task: &Task, movement: &TaskMove, pane: &str) -> Vec<(String, Value)> {
    vec![
        events::moved(task, movement),
        events::claimed(task, pane),
        events::phrase_changed(task),
        events::updated(task),
    ]
}

mod pane;
mod retry;
mod unowned;
mod worktree_step;

pub(crate) use retry::DispatchRetries;
pub(super) use unowned::release_pane_of_taken_back;

#[cfg(test)]
mod tests;
