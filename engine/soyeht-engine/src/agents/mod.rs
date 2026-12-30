pub mod account;
pub(crate) mod adapter_consent;
pub(crate) mod adapter_directory;
pub(crate) mod adapter_install;
pub mod attachments;
pub mod authentication;
pub(crate) mod auto_mode;
pub mod batch;
mod carried;
pub mod catalog;
pub(crate) mod chief_panes;
pub(crate) mod closing;
pub mod commands;
pub mod configuration;
pub mod continuation;
pub mod custom;
pub mod delivery;
mod digest;
pub(crate) mod draft;
pub mod driver;
pub(crate) mod early_rows;
pub mod effects;
pub mod environment;
pub mod failures;
pub mod filesystem;
pub mod forms;
pub(crate) mod handover;
pub(crate) mod harness_name;
mod harness_sign_in;
mod held_updates;
pub mod hooks;
pub mod idle;
pub(crate) mod launch_refresh;
pub mod lifecycle;
pub mod mcp;
pub(crate) mod message_rate;
pub mod methods;
pub(crate) mod mode_ceiling;
pub mod naming;
pub mod opening;
pub mod orphans;
pub(crate) mod package_runner;
pub mod pane_open;
pub mod peer;
pub mod pending;
pub(crate) mod persona;
mod pinned_adapter;
pub(crate) mod preparation;
mod problem;
mod prompt_errors;
mod prompt_files;
mod prompt_request;
pub mod purpose;
pub mod questions;
pub(crate) mod queued_cancel;
pub mod recovery;
pub mod registry;
mod reset;
pub mod responses;
pub mod roster;
pub mod sender_line;
mod sign_in;
mod staging;
pub mod state;
pub mod subagents;
pub mod switching;
pub mod terminals;
mod tool_outcome;
pub mod transcript;
pub mod updates;
pub(crate) mod user_cli;

pub(crate) use prompt_request::prompt;

use crate::{
    caller::Caller,
    core::{Core, persist_pane},
    errors::{self, Result},
    model::StoredPane,
    ports::StorePort,
};
use serde_json::Value;
use soyeht_acp::Message;
use soyeht_protocol::{
    HarnessSetupReason, HarnessSetupState, Pane, PaneState, ProbeCapability, PromptItem,
    TranscriptMessage, Workspace, event, ndjson::Decoder,
};
use soyeht_store::{
    agents::{self, AgentModelRefusal, NativeRequest, Outgoing},
    database::{Change, Mutation},
};
use state::State;
use std::collections::{BTreeMap, VecDeque};
use uuid::Uuid;

pub struct Running {
    pub state: State,
    pub decoder: Decoder,
    pub(crate) idle: idle::Idle,
    /// The disk work of its file requests that is out, off the lock (see `effects`).
    files_under_way: Option<effects::file_work::UnderWay>,
    /// The folder its files are held to, once it asked for one.
    folder: Option<std::sync::Arc<filesystem::Folder>>,
    prompt_files: Option<prompt_files::Read>,
    /// Until when each connected client's unsent draft holds this pane (`agents::draft`).
    pub(crate) draft_holders: BTreeMap<String, i64>,
}
impl Running {
    pub fn new(state: State) -> Self {
        Self {
            decoder: Decoder::new(state.acknowledged_offset),
            state,
            idle: Default::default(),
            files_under_way: None,
            folder: None,
            prompt_files: None,
            draft_holders: BTreeMap::new(),
        }
    }
}

#[derive(Default)]
pub struct Changes {
    pub attention: Vec<soyeht_protocol::AttentionItem>,
    pub clear_attention: bool,
    pub remove_attention: Vec<String>,
    pub clear_failed_probes: bool,
    pub completed_user: Option<pending::Completion>,
    pub replay_messages: bool,
    pub clear_replay: bool,
    /// The stored transcript goes: the person starts the conversation over.
    pub clear_transcript: bool,
    pub publish_replay: bool,
    pub retire_instance: Option<(String, String)>,
    pub messages: Vec<TranscriptMessage>,
    pub received: Vec<NativeRequest>,
    pub answers: Vec<(String, Value)>,
    pub outgoing: Vec<Message>,
    pub probes: Vec<ProbeCapability>,
    pub events: Vec<(String, Value)>,
    pub model_refusal: Option<AgentModelRefusal>,
    /// The harness's remembered protocol sign-in changes with this commit.
    pub(crate) sign_in: Option<harness_sign_in::SignInChange>,
    /// The package a person acknowledged with this commit (ADR 0143).
    pub(crate) acknowledged_package: Option<String>,
    pub workspace_layout: Option<Workspace>,
    /// A sign-in terminal closed with this commit once the agent confirmed sign-in.
    pub closed_login_pane: Option<StoredPane>,
    pub(crate) message_rate: Option<(String, String, i64, i64)>,
    /// The commit stops the pane for a reason that says nothing of the harness's setup (the
    /// mode ceiling of the agent that started it), so what is recorded of the harness stays.
    pub(crate) setup_unaffected: bool,
    /// The row of the move this commit writes: a move that fences or releases this pane.
    pub(crate) moves: Option<soyeht_store::moves::MoveRow>,
    pub(crate) task_owner_loss: Option<crate::tasks::TaskOwnerLoss>,
    pub(crate) task_human_move: Option<crate::tasks::TaskHumanMove>,
    pub(crate) task_blocking: Option<crate::tasks::blocking::TaskBlockingChange>,
    pub(crate) task_dispatch: Option<crate::tasks::dispatching::TaskDispatchChange>,
    pub(crate) task_feedback: Option<crate::tasks::feedback::TaskFeedbackChange>,
    pub(crate) task_editor_feedback: Option<crate::tasks::feedback::TaskEditorFeedbackChange>,
    pub(crate) task_loop: Option<crate::tasks::looping::TaskLoopChange>,
    pub(crate) editor_agent_write: Option<crate::editor::agent_review::AgentWriteChange>,
    /// The messages of the records applied before this one in the same batch, which are not in
    /// the store yet.
    pub(crate) earlier: batch::Earlier,
}

pub fn native_error(error: soyeht_acp::Error) -> errors::Error {
    errors::invalid(error.to_string())
}

/// The pane runs a turn that waits for nobody.
fn show_working(pane: &mut Pane) {
    pane.state = PaneState::Working;
    pane.phrase = "Agent is working".into();
}

fn outgoing_messages(
    pane: &str,
    saved: &StoredPane,
    messages: &[Message],
) -> Result<Vec<Outgoing>> {
    if messages.is_empty() {
        return Ok(Vec::new());
    }
    let instance_id = saved
        .instance_id
        .as_ref()
        .ok_or_else(|| errors::ptyd_unavailable("Agent process is not adopted"))?;
    let supervisor_id = saved
        .supervisor_id
        .as_ref()
        .ok_or_else(|| errors::ptyd_unavailable("Agent supervisor is not adopted"))?;
    messages
        .iter()
        .map(|message| {
            Ok(Outgoing {
                operation_key: Uuid::new_v4().to_string(),
                pane_id: pane.into(),
                generation: saved.pane.generation,
                instance_id: instance_id.clone(),
                supervisor_id: supervisor_id.clone(),
                bytes: message.encode().map_err(native_error)?,
                accepted_bytes: 0,
                attempt: 0,
            })
        })
        .collect()
}

struct AgentPersistence<'a> {
    id: &'a str,
    saved: &'a StoredPane,
    state: &'a State,
    /// The agent had stopped before this commit.
    stopped_before: bool,
    old_queue: &'a VecDeque<PromptItem>,
    changes: &'a Changes,
    outgoing: &'a [Outgoing],
    emit_attention: bool,
}

fn persist_agent_metadata(
    tx: &Change<'_>,
    changes: &Changes,
    at_ms: i64,
) -> soyeht_store::database::Result<()> {
    if let Some(refusal) = &changes.model_refusal {
        agents::save_model_refusal(tx, refusal)?;
    }
    if let Some(change) = &changes.sign_in {
        change.persist(tx)?;
    }
    if let Some(package) = &changes.acknowledged_package {
        soyeht_store::adapter_acknowledgement::acknowledge(tx, package, at_ms)?;
    }
    if let Some((sender, target, at_ms, since_ms)) = &changes.message_rate {
        agents::record_message(tx, sender, target, *at_ms, *since_ms)?;
    }
    Ok(())
}

fn persist_harness_readiness(
    tx: &Change<'_>,
    state: &State,
    stopped_before: bool,
    changes: &Changes,
) -> soyeht_store::database::Result<()> {
    // The commit that stops an agent says what became of its harness. A later one on the stopped
    // agent (a move's row, a task's notice) says nothing of it.
    if changes.setup_unaffected || (stopped_before && state.phase == state::Phase::Faulted) {
        return Ok(());
    }
    if let Some((status, reason)) = readiness_after_changes(state, changes) {
        agents::save_harness_readiness(tx, &state.launch.id, status, reason, state.last_update_ms)?;
    }
    Ok(())
}

fn readiness_after_changes(
    state: &State,
    changes: &Changes,
) -> Option<(HarnessSetupState, Option<HarnessSetupReason>)> {
    let has_event = |name: &str| changes.events.iter().any(|(event, _)| event == name);
    if state.phase == state::Phase::Faulted {
        Some((
            HarnessSetupState::CheckSetup,
            Some(if state.initialized.is_some() {
                HarnessSetupReason::SessionFailed
            } else {
                HarnessSetupReason::LaunchFailed
            }),
        ))
    } else if state.auth_required
        && (has_event(event::PANE_SESSION_STARTED)
            || has_event(event::PANE_NEEDS_LOGIN)
            || has_event(event::PANE_AUTH_FINISHED))
    {
        Some((
            HarnessSetupState::SignIn,
            Some(HarnessSetupReason::AuthenticationRequired),
        ))
    } else if has_event(event::PANE_SESSION_STARTED)
        || has_event(event::PANE_AUTH_FINISHED)
        || has_event(event::PANE_TURN_ENDED)
    {
        Some((HarnessSetupState::Ready, None))
    } else {
        None
    }
}

fn persist_agent_checkpoint(
    tx: &Change<'_>,
    id: &str,
    generation: u32,
    (state, stopped_before): (&State, bool),
    changes: &Changes,
) -> soyeht_store::database::Result<()> {
    agents::save_runtime(tx, id, generation, state)?;
    persist_harness_readiness(tx, state, stopped_before, changes)
}

fn persist_completion(
    tx: &Change<'_>,
    completion: Option<&pending::Completion>,
) -> soyeht_store::database::Result<()> {
    if let Some(completion) = completion {
        let changed = tx.update_idempotency_result(
            &completion.user.scope,
            &completion.user.key,
            &completion.stored(),
        )?;
        if !changed {
            return Err(soyeht_store::database::Error::NativeEffectNotFound);
        }
    }
    Ok(())
}

fn persist_workspace_layout(
    tx: &Change<'_>,
    workspace: Option<&Workspace>,
) -> soyeht_store::database::Result<()> {
    if let Some(workspace) = workspace {
        tx.update_workspace(workspace)?;
    }
    Ok(())
}

impl AgentPersistence<'_> {
    /// The replay being read is discarded, or the whole conversation is.
    fn drop_transcripts(&self, tx: &Change<'_>) -> soyeht_store::database::Result<()> {
        if self.changes.clear_replay {
            agents::discard_replay(tx, self.id)?;
        }
        if self.changes.clear_transcript {
            agents::clear_transcript(tx, self.id)?;
        }
        Ok(())
    }

    fn apply(
        self,
        tx: &Change<'_>,
        mut events: Vec<(String, Value)>,
        result: Value,
    ) -> soyeht_store::database::Result<(Value, Vec<(String, Value)>)> {
        persist_completion(tx, self.changes.completed_user.as_ref())?;
        if let Some((instance, supervisor)) = &self.changes.retire_instance {
            tx.retire_agent_outbox_process(self.id, instance, supervisor)?;
        }
        if let Some(row) = &self.changes.moves {
            soyeht_store::moves::save(tx, row)?;
        }
        if let Some(loss) = &self.changes.task_owner_loss {
            loss.persist(tx)?;
            events.extend(loss.events());
        }
        if let Some(movement) = &self.changes.task_human_move {
            movement.persist(tx)?;
            events.extend(movement.events());
        }
        if let Some(blocking) = &self.changes.task_blocking {
            blocking.persist(tx)?;
        }
        if let Some(dispatch) = &self.changes.task_dispatch {
            dispatch.persist(tx)?;
        }
        if let Some(feedback) = &self.changes.task_feedback {
            feedback.persist(tx)?;
        }
        if let Some(feedback) = &self.changes.task_editor_feedback {
            feedback.persist(tx)?;
        }
        if let Some(task_loop) = &self.changes.task_loop {
            task_loop.persist(tx)?;
        }
        if let Some(write) = &self.changes.editor_agent_write {
            write.persist(tx)?;
        }
        persist_agent_metadata(tx, self.changes, self.state.last_update_ms)?;
        persist_pane(tx, self.saved)?;
        if let Some(login) = &self.changes.closed_login_pane {
            persist_pane(tx, login)?;
        }
        persist_workspace_layout(tx, self.changes.workspace_layout.as_ref())?;
        persist_agent_checkpoint(
            tx,
            self.id,
            self.saved.pane.generation,
            (self.state, self.stopped_before),
            self.changes,
        )?;
        let attention_changed = self.changes.clear_attention
            || !self.changes.attention.is_empty()
            || !self.changes.remove_attention.is_empty();
        if self.changes.clear_attention {
            tx.clear_attention(self.id)?;
        }
        for attention in &self.changes.remove_attention {
            tx.remove_attention(self.id, attention)?;
        }
        for attention in &self.changes.attention {
            agents::save_attention(tx, &self.saved.pane.workspace_id, attention)?;
        }
        if attention_changed && self.emit_attention {
            let items = agents::attention_in_change(tx, &self.saved.pane.workspace_id)?;
            events.push(crate::model::attention_changed(
                &self.saved.pane.workspace_id,
                &items,
            ));
        }
        if self.changes.clear_failed_probes {
            tx.clear_failed_probes(&self.state.fingerprint)?;
        }
        self.drop_transcripts(tx)?;
        for prompt in self.old_queue {
            if !self
                .state
                .queue
                .iter()
                .any(|item| item.prompt_id == prompt.prompt_id)
            {
                agents::remove_prompt(tx, self.id, &prompt.prompt_id)?;
            }
        }
        for prompt in &self.state.queue {
            if !self
                .old_queue
                .iter()
                .any(|item| item.prompt_id == prompt.prompt_id)
            {
                agents::enqueue_prompt(tx, self.id, prompt)?;
            }
        }
        for request in &self.changes.received {
            agents::receive(tx, request)?;
        }
        for (request, answer) in &self.changes.answers {
            agents::answer(tx, request, answer)?;
        }
        for message in &self.changes.messages {
            if self.changes.replay_messages {
                agents::stage_message(tx, self.id, message)?;
            } else {
                agents::save_message(tx, self.id, message)?;
            }
        }
        if self.changes.publish_replay {
            agents::publish_replay(tx, self.id, self.saved.pane.generation)?;
        }
        for output in self.outgoing {
            agents::enqueue(tx, output)?;
        }
        for probe in &self.changes.probes {
            agents::save_probe(tx, &self.state.fingerprint, probe)?;
        }
        Ok((result, events))
    }
}

impl Core {
    pub fn agent_state(&self, id: &str) -> Result<State> {
        if self.panes.get(id).is_none_or(|p| p.stored.closed) {
            return Err(errors::not_found("Pane not found"));
        }
        self.agents
            .get(id)
            .map(|agent| agent.state.clone())
            .ok_or_else(|| errors::invalid("Agent pane required"))
    }

    pub(crate) fn replace_agent_state(&mut self, id: &str, state: State) -> Result<()> {
        let running = errors::invariant(self.agents.get_mut(id), "Agent runtime disappeared")?;
        running.state = state;
        running.idle.touch();
        Ok(())
    }

    fn install_committed_agent(&mut self, id: &str, saved: StoredPane, state: State) -> Result<()> {
        let pane = errors::invariant(
            self.panes.get_mut(id),
            "Agent pane disappeared before commit publication",
        )?;
        pane.stored = saved;
        let closed = pane.stored.closed;
        let unwritten = closed.then(|| pane.screen.release()).flatten();
        if closed {
            if let Some(unwritten) = unwritten {
                crate::terminal_writes::finish_closed(self, id, unwritten);
            }
            self.remove_damaged_history(id);
            self.supervisor_retry.dispatch_retries.forget_lost_tasks(id);
        }
        let model_before = self
            .agents
            .get(id)
            .and_then(|running| crate::usage::opencode_model(&running.state))
            .map(str::to_owned);
        // A pane moved to another provider changes what the OpenCode meter follows.
        let model_changed = model_before.as_deref() != crate::usage::opencode_model(&state);
        if let Some(running) = self.agents.get_mut(id) {
            // A hold that is over takes with it what ending it failed: the next starts afresh.
            if state.draft_until_ms == 0 {
                running.idle.draft_end.succeeded();
            }
            if closed {
                running.files_under_way = None;
                running.folder = None;
                running.prompt_files = None;
                running.draft_holders.clear();
            }
            running
                .idle
                .retain_acknowledged_terminals(|terminal| state.terminals.contains_key(terminal));
            running.state = state;
            running.idle.touch();
        } else {
            self.agents.track(id.to_owned(), state);
        }
        if model_changed {
            self.usage.wake();
        }
        Ok(())
    }

    /// No in-memory state or native bytes change until the whole transaction
    /// commits. `user` retains the existing client idempotency and actor scope.
    pub fn commit_agent(
        &mut self,
        saved: StoredPane,
        state: State,
        changes: Changes,
        user: Option<(&str, &str, &Value)>,
        result: Value,
    ) -> Result<Mutation> {
        let caller = user
            .map(|(connection, method, params)| Caller::of(self, connection, method, params))
            .transpose()?;
        self.commit_agent_as(saved, state, changes, caller, result)
    }

    /// The same, for a request whose connection may be gone.
    pub(crate) fn commit_agent_as(
        &mut self,
        mut saved: StoredPane,
        state: State,
        changes: Changes,
        caller: Option<Caller>,
        result: Value,
    ) -> Result<Mutation> {
        let id = saved.pane.pane_id.clone();
        saved.pane.agent = Some(state.public(self.now_ms()));
        let protocol_label_changed = self.panes.get(&id).is_none_or(|running| {
            running.stored.pane.state != saved.pane.state
                || running.stored.pane.source != saved.pane.source
                || running
                    .stored
                    .pane
                    .agent
                    .as_ref()
                    .zip(saved.pane.agent.as_ref())
                    .is_none_or(|(old, new)| {
                        old.harness != new.harness || old.version != new.version
                    })
        }) && saved.pane.source
            == soyeht_protocol::StateSource::Protocol;
        let before = self.agents.get(&id).map(|agent| &agent.state);
        let old_queue = before.map(|state| state.queue.clone()).unwrap_or_default();
        let stopped_before = before.is_some_and(|state| state.phase == state::Phase::Faulted);
        let outgoing = outgoing_messages(&id, &saved, &changes.outgoing)?;
        let mut events = changes.events.clone();
        // A closing commit already carries `pane.closed`; a client that applied a state or pane
        // update after it would bring the closed pane back.
        if !saved.closed
            && self.panes.get(&id).is_none_or(|running| {
                running.stored.pane.state != saved.pane.state
                    || running.stored.pane.source != saved.pane.source
                    || running.stored.pane.confidence != saved.pane.confidence
                    || running.stored.pane.phrase != saved.pane.phrase
            })
        {
            events.push(crate::core::state_event(&saved)?);
        }
        if !saved.closed
            && self
                .panes
                .get(&id)
                .is_none_or(|running| running.stored.pane != saved.pane)
        {
            events.push(crate::model::pane_updated(&saved.pane)?);
        }
        let persistence = AgentPersistence {
            id: &id,
            saved: &saved,
            state: &state,
            stopped_before,
            old_queue: &old_queue,
            changes: &changes,
            outgoing: &outgoing,
            emit_attention: true,
        };
        let change = |tx: &Change<'_>| persistence.apply(tx, events, result);
        let mutation = if let Some(caller) = caller {
            caller.mutate(self, change)?
        } else {
            let mutation = StorePort::mutate(
                &mut self.store,
                "engine-agent",
                &Uuid::new_v4().to_string(),
                "transition",
                change,
            )
            .map_err(errors::storage)?;
            self.publish(&mutation.events)?;
            mutation
        };
        if !mutation.repeated {
            if let Some(completion) = &changes.completed_user {
                self.publish_native_completion(completion)?;
            }
            self.install_committed_agent(&id, saved, state)?;
            if let Some(login) = &changes.closed_login_pane {
                errors::invariant(
                    self.panes.get_mut(&login.pane.pane_id),
                    "Completed sign-in pane disappeared before commit publication",
                )?
                .stored = login.clone();
                self.finish_close(&login.pane.pane_id)?;
            }
            if protocol_label_changed && self.agent_captures.contains_key(&id) {
                self.record_agent_label(&id)?;
            }
            if let Some(write) = changes.editor_agent_write {
                self.install_agent_write(write);
            }
        }
        Ok(mutation)
    }
}

#[cfg(test)]
mod user_update_tests;

#[cfg(test)]
mod readiness_tests {
    use super::{
        Changes, readiness_after_changes,
        state::{Phase, State},
    };
    use crate::{core::Core, ports::StorePort};
    use serde_json::json;
    use soyeht_protocol::{HarnessLaunch, HarnessSetupReason, HarnessSetupState};

    #[test]
    fn session_started_does_not_clear_a_prior_authentication_failure() {
        let mut state = State::new(
            HarnessLaunch {
                id: "fake".into(),
                name: "Fake".into(),
                command: "/fake".into(),
                args: vec![],
                version: "1".into(),
                environment: None,
            },
            "digest".into(),
            None,
        )
        .unwrap();
        state.phase = Phase::Ready;
        state.auth_required = true;
        let started = Changes {
            events: vec![("pane.session_started".into(), json!({}))],
            ..Changes::default()
        };
        assert_eq!(
            readiness_after_changes(&state, &started),
            Some((
                HarnessSetupState::SignIn,
                Some(HarnessSetupReason::AuthenticationRequired)
            ))
        );
        state.auth_required = false;
        let authenticated = Changes {
            events: vec![("pane.auth_finished".into(), json!({"ok":true}))],
            ..Changes::default()
        };
        assert_eq!(
            readiness_after_changes(&state, &authenticated),
            Some((HarnessSetupState::Ready, None))
        );
    }

    /// The commit that stops an agent says its harness failed. A later commit on the stopped agent
    /// (a move's row, a task's notice) says nothing new of it, and must not undo what another
    /// agent of the harness proved since.
    #[test]
    fn a_later_commit_on_a_stopped_agent_leaves_what_is_known_of_its_harness() {
        let (mut core, directory) = crate::test_panes::core_with_agent(&[]);
        let harness = core.agent_state("agent").unwrap().launch.id;
        let known = |core: &Core| {
            let recorded = core.store.harness_readiness(&harness);
            recorded.unwrap().unwrap().state
        };
        core.fail_agent("agent", "The agent crashed").unwrap();
        assert_eq!(known(&core), HarnessSetupState::CheckSetup);
        StorePort::mutate(&mut core.store, "test", "ready", "ready", |change| {
            let ready = HarnessSetupState::Ready;
            soyeht_store::agents::save_harness_readiness(change, &harness, ready, None, 1)?;
            Ok((json!({}), Vec::new()))
        })
        .unwrap();
        let saved = core.pane("agent").unwrap().stored.clone();
        let state = core.agent_state("agent").unwrap();
        core.commit_agent(saved, state, Changes::default(), None, json!({}))
            .unwrap();
        assert_eq!(known(&core), HarnessSetupState::Ready);
        crate::test_paths::remove_after(core, directory);
    }
}

#[cfg(test)]
mod usage_follow_tests {
    use crate::test_panes;
    use soyeht_protocol::{ConfigOption, ConfigType, ConfigValue};
    use std::time::Duration;

    fn model_option(model: &str) -> ConfigOption {
        ConfigOption {
            id: "model".into(),
            name: "Model".into(),
            description: None,
            category: Some("model".into()),
            r#type: ConfigType::Select,
            current_value: ConfigValue::V0(model.into()),
            options: Vec::new(),
        }
    }

    async fn woke(core: &crate::core::Core) -> bool {
        let signal = core.usage.woken();
        tokio::time::timeout(Duration::from_millis(100), signal.notified())
            .await
            .is_ok()
    }

    #[tokio::test]
    async fn committing_a_new_opencode_model_wakes_the_usage_schedule_and_nothing_else_does() {
        let (mut core, directory) = test_panes::core_with_agent(&[]);
        let saved = core.panes["agent"].stored.clone();
        let mut state = core.agents.agent("agent").state.clone();
        state.launch.id = "registry.opencode".into();
        state.options.values = vec![model_option("zai-coding-plan/glm-5.3")];
        // The harness changes first: the pane now has a model the meter can follow.
        core.install_committed_agent("agent", saved.clone(), state.clone())
            .unwrap();
        assert!(woke(&core).await);
        // The same model again leaves the schedule alone.
        core.install_committed_agent("agent", saved.clone(), state.clone())
            .unwrap();
        assert!(!woke(&core).await);
        // The pane is moved to another provider.
        state.options.values = vec![model_option("opencode-go/glm-5.3-flash")];
        core.install_committed_agent("agent", saved, state).unwrap();
        assert!(woke(&core).await);
        crate::test_paths::remove_after(core, directory);
    }
}
