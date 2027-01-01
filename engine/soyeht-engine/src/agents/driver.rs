use super::{
    Changes,
    batch::Earlier,
    effects::FileWork,
    prompt_files,
    purpose::Purpose,
    questions, responses, sign_in,
    state::{Phase, State},
    transcript, updates,
};
use crate::{
    core::Core,
    errors::{self, Result},
    ports::{Clock, StorePort},
};
use serde_json::{Value, json};
use soyeht_acp::{Message, RpcError, rpc::Record as NativeRecord};
use soyeht_protocol::{
    PaneState, ProbeCapability, ProbeResult, PromptItem, TranscriptKind, TranscriptRole,
    ndjson::Decoder,
};
use soyeht_ptyd::wire::Request;
use std::sync::Arc;

/// How long a probe may stay silent before the agent restarts without its answers.
const PROBE_DEADLINE_MS: i64 = soyeht_protocol::limits::PROBE_TIMEOUT_SEC as i64 * 1000;

fn next_prompt<S: StorePort, C: Clock + ?Sized>(
    store: &S,
    clock: &C,
    pane: &str,
    generation: u32,
    state: &mut super::state::State,
) -> Result<(Vec<soyeht_store::agents::NativeRequest>, Option<PromptItem>)> {
    let open = store.agent_open_requests(pane).map_err(errors::storage)?;
    let next = state.take_next(generation, clock.now_ms(), !open.is_empty())?;
    Ok((open, next))
}

#[derive(Clone, Copy)]
struct NativeContext<'a> {
    pane: &'a str,
    source_seq: u64,
    now_ms: i64,
    timestamp: &'a str,
}

fn native_error_response(id: serde_json::Value, code: i32, message: String) -> Message {
    Message::Response {
        id,
        result: Err(RpcError {
            code,
            message,
            data: None,
        }),
    }
}

fn reject_question(
    pane: &str,
    state: &mut super::state::State,
    generation: u32,
    id: Value,
    method: &str,
    error: crate::errors::Error,
    changes: &mut Changes,
) -> Result<()> {
    let reason = match &error {
        errors::Error::InvalidParams(reason) => reason.as_str(),
        _ => "The request could not be displayed safely",
    };
    if method == "session/request_permission" {
        let notice =
            format!("Soyeht blocked this permission request: {reason}. Nothing was approved.");
        let message = transcript::new_message(
            state,
            generation,
            TranscriptRole::System,
            TranscriptKind::System,
            notice,
            true,
        )?;
        transcript::put(changes, pane, message, "system_message")?;
    }
    changes
        .outgoing
        .push(native_error_response(id, -32602, error.to_string()));
    Ok(())
}

impl Core {
    fn apply_native_message(
        &self,
        context: NativeContext<'_>,
        message: Message,
        state: &mut super::state::State,
        saved: &mut crate::model::StoredPane,
        earlier: Earlier,
    ) -> Result<(Changes, bool)> {
        let NativeContext {
            pane,
            source_seq,
            now_ms,
            timestamp,
        } = context;
        let mut changes = Changes {
            earlier,
            ..Changes::default()
        };
        let observed_turn_activity = match message {
            response @ Message::Response { .. } => {
                responses::response(
                    &self.store,
                    &responses::Runtime {
                        data_directory: &self.directory,
                        now_ms,
                        timestamp,
                    },
                    state,
                    saved,
                    response,
                    &mut changes,
                )?;
                true
            }
            Message::Notification { method, params } => {
                if method == soyeht_acp::session::UPDATE {
                    let observed = updates::update(
                        &self.store,
                        pane,
                        saved.pane.generation,
                        state,
                        &params,
                        timestamp,
                        &mut changes,
                    )?;
                    // The turn is cancelled and its task goes back to the queue, as when the
                    // pane stops: a task nobody works on is not left in progress.
                    if super::configuration::hold_turn_above_ceiling(
                        &self.store,
                        pane,
                        state,
                        saved,
                        &mut changes,
                        (now_ms, timestamp),
                    )? {
                        changes.task_owner_loss = self
                            .task_owner_loss(pane, super::configuration::MODE_CEILING_RETURNED)?;
                    }
                    observed
                } else {
                    false
                }
            }
            Message::Request { id, method, params } => {
                if let Some(prior) = self
                    .store
                    .agent_request_at(pane, saved.pane.generation, source_seq)
                    .map_err(errors::storage)?
                {
                    if prior.native_id != id || prior.method != method || prior.params != params {
                        return Err(errors::resync_required(
                            "Native request replay changed identity",
                        ));
                    }
                    // Receipt and native outbox were committed together. The
                    // outbox resumes its byte offset instead of sending twice.
                } else if questions::asks_the_person(&method) {
                    let earlier = changes.earlier;
                    let request = (id, method.as_str(), params);
                    changes = self.receive_question(context, request, (state, saved), earlier)?;
                } else if matches!(
                    method.as_str(),
                    "fs/read_text_file"
                        | "fs/write_text_file"
                        | "terminal/create"
                        | "terminal/output"
                        | "terminal/wait_for_exit"
                        | "terminal/kill"
                        | "terminal/release"
                ) {
                    if let Err(error) = super::effects::require_session(state, &params) {
                        changes
                            .outgoing
                            .push(native_error_response(id, -32602, error.to_string()));
                    } else {
                        changes.received.push(super::effects::receive(
                            pane,
                            saved.pane.generation,
                            source_seq,
                            id,
                            method,
                            params,
                            now_ms,
                        ));
                    }
                } else {
                    changes.outgoing.push(native_error_response(
                        id,
                        -32601,
                        "Client method unavailable".into(),
                    ));
                }
                true
            }
        };
        Ok((changes, observed_turn_activity))
    }

    /// Stages a permission or form question, or refuses one that cannot be shown safely.
    fn receive_question(
        &self,
        context: NativeContext<'_>,
        (id, method, params): (Value, &str, Value),
        (state, saved): (&mut State, &mut crate::model::StoredPane),
        earlier: Earlier,
    ) -> Result<Changes> {
        let pane_names: questions::PaneNames<'_> = self
            .panes
            .values()
            .map(|running| &running.stored.pane)
            .filter(|other| other.workspace_id == saved.pane.workspace_id)
            .map(|other| (other.pane_id.as_str(), other.name.as_str()))
            .collect();
        let subagent = super::subagents::owner(state, params["sessionId"].as_str());
        let tracked_tool = params["toolCall"]["toolCallId"]
            .as_str()
            .map(|id| {
                updates::tracked_tool(&self.store, &earlier, context.pane, state, subagent, id)
            })
            .transpose()?
            .flatten()
            .and_then(|message| message.tool)
            .map(|tool| json!(tool));
        let mut question = Changes {
            earlier,
            ..Changes::default()
        };
        let incoming = questions::Incoming {
            source_seq: context.source_seq,
            native_id: id.clone(),
            method,
            params,
            now_ms: context.now_ms,
            timestamp: context.timestamp,
            pane_names: &pane_names,
            tracked_tool,
        };
        if let Err(error) = questions::receive(state, saved, incoming, &mut question) {
            let mut refusal = Changes {
                earlier: question.earlier,
                ..Changes::default()
            };
            let generation = saved.pane.generation;
            reject_question(
                context.pane,
                state,
                generation,
                id,
                method,
                error,
                &mut refusal,
            )?;
            return Ok(refusal);
        }
        Ok(question)
    }

    /// Applies one record to `state` and `saved`, which the caller commits.
    pub(super) fn apply_native_record(
        &self,
        pane: &str,
        record: NativeRecord,
        advances_stream: bool,
        (state, saved): (&mut State, &mut crate::model::StoredPane),
        earlier: Earlier,
    ) -> Result<Changes> {
        let was_no_signal = saved.pane.state == PaneState::NoSignal;
        let had_active_prompt = state.active.is_some();
        let now_ms = self.now_ms();
        let timestamp = self.timestamp();
        let (mut changes, observed_turn_activity) = self.apply_native_message(
            NativeContext {
                pane,
                source_seq: record.from_seq,
                now_ms,
                timestamp: &timestamp,
            },
            record.message,
            state,
            saved,
            earlier,
        )?;
        // Unknown native frames keep the durable elapsed wait visible. That is
        // deliberately conservative while the notice is non-destructive: the
        // observed wedge emits catalogue noise without producing turn output.
        // Never attach automatic cancellation or restart to this classification.
        if had_active_prompt && observed_turn_activity {
            state.active_output_observed = true;
            state.active_silent_since_ms = None;
        }
        if advances_stream {
            state.acknowledged_offset = record.to_seq;
        }
        state.last_update_ms = self.now_ms();
        if saved.pane.state == PaneState::NoSignal && (!had_active_prompt || observed_turn_activity)
        {
            saved.pane.state = if state.active.is_some() {
                PaneState::Working
            } else if state.phase == Phase::Ready {
                PaneState::Idle
            } else {
                PaneState::Starting
            };
            saved.pane.phrase = "Agent protocol resumed".into();
        }
        if was_no_signal && saved.pane.state != PaneState::NoSignal {
            changes.remove_attention.push(format!("{pane}:no-signal"));
        }
        saved.pane.source = soyeht_protocol::StateSource::Protocol;
        saved.pane.confidence = 1.0;
        Ok(changes)
    }

    pub(crate) fn native_record(
        &mut self,
        pane: &str,
        record: NativeRecord,
        advances_stream: bool,
    ) -> Result<()> {
        let mut state = self.agent_state(pane)?;
        let mut saved = self.pane(pane)?.stored.clone();
        let changes = self.apply_native_record(
            pane,
            record,
            advances_stream,
            (&mut state, &mut saved),
            Earlier::default(),
        )?;
        self.commit_agent(saved, state, changes, None, json!({}))?;
        Ok(())
    }

    pub fn poll_agent(&mut self, pane: &str) -> Result<()> {
        if self.agents.require(pane)?.state.phase == Phase::Faulted {
            if !self.faulted_agent_has_work(pane) {
                return Ok(());
            }
            // A sign-in can finish after its agent stopped; the person's
            // completed sign-in must still bring the agent back.
            self.poll_agent_authentication(pane)?;
            return self.close_agent_processes(pane);
        }
        let shown = &self.pane(pane)?.stored.pane;
        let state = &self.agents.require(pane)?.state;
        if state.phase == Phase::RestartAfterProbe {
            // Nothing the replaced process still says is read: it may be the late answer to a
            // request the pane gave up on.
            if shown.r#move.is_none() && state.harness_switch.is_none() {
                return self.restart_after_probe(pane);
            }
            if shown.state == PaneState::Dead {
                return Ok(());
            }
        }
        // An idle agent that said nothing is read at a slower pace (see `read_ahead`).
        let owner = crate::read_ahead::agent(pane);
        if self.agent_may_rest(pane) {
            return Ok(());
        }
        let hooks = Arc::clone(&self.hooks);
        hooks.before_agent_poll(self, pane)?;
        self.reach_process_start(pane)?;
        self.decode_agent_log(pane)?;
        let stored = &self.pane(pane)?.stored;
        let sequence_base = stored.sequence_base;
        let instance_id = errors::invariant(
            stored.instance_id.clone(),
            "Agent process has no adopted instance",
        )?;
        if !self.pane(pane)?.screen.has_room() {
            // The disk has not taken what is here, and the supervisor keeps the rest. The agent goes
            // on with what is asked of it.
            return self.advance_if_due(pane);
        }
        let seq = self.pane(pane)?.screen.next_offset() - sequence_base;
        // The read waits for the supervisor off the lock (ADR 0119): with none ready the agent
        // waits for the next tick.
        let Some(read) = self.take_read(&owner, &instance_id, seq, true)? else {
            return Ok(());
        };
        let output = read.output;
        self.append_agent_output(pane, &output, seq)?;
        // The next read starts while the rest of the poll runs, unless an idle agent said nothing.
        let quiet = output.from_seq == seq && output.next_seq == seq && !output.exited;
        if quiet && self.agents.require(pane)?.is_settled(self.now_ms()) {
            self.pause_reads(&owner);
        } else if !(output.exited && output.next_seq == output.end_seq) {
            let next = self.pane(pane)?.screen.next_offset() - sequence_base;
            self.start_read(&owner, &instance_id, next, true)?;
        }
        self.decode_agent_log(pane)?;
        // A flush that could not be made is asked for again here.
        self.acknowledge_when_durable(pane, &instance_id)?;
        self.acknowledge_agent(pane);
        if output.exited {
            // Exit does not imply that the last page has been consumed. Keep
            // draining before retiring the process or trying to write to it.
            if output.next_seq != output.end_seq
                || self.agents.require(pane)?.decoder.next_offset() != output.end_seq
            {
                return Ok(());
            }
            if self.agents.require(pane)?.state.phase != Phase::RestartAfterProbe {
                let reason = super::failures::exit_reason(read.exit_code);
                return self.fail_agent(pane, &reason);
            }
        }
        self.advance_if_due(pane)
    }

    /// An idle agent has nothing to advance until its state changes.
    fn advance_if_due(&mut self, pane: &str) -> Result<()> {
        if self.agents.require(pane)?.is_settled(self.now_ms()) {
            return Ok(());
        }
        self.advance_pass(pane)
    }

    /// Tells the supervisor what it may drop of the output of the agent `pane`: what its log has on
    /// the disk to stay, and no more than the checkpoint of its state covers. It is asked where either
    /// of the two moves.
    pub(crate) fn acknowledge_agent(&mut self, pane: &str) {
        let Some((instance_id, flushed)) = self.panes.get(pane).and_then(|running| {
            let base = running.stored.sequence_base;
            let flushed = running.screen.flushed_through().saturating_sub(base);
            Some((running.stored.instance_id.clone()?, flushed))
        }) else {
            return;
        };
        let Some(running) = self.agents.get_mut(pane) else {
            return;
        };
        let seq = flushed.min(running.state.acknowledged_offset);
        if running.idle.needs_acknowledgement(&instance_id, seq) {
            // Nobody waits for it: the supervisor keeps the output a little longer if it fails.
            self.send_later(Request::Ack { instance_id, seq });
        }
    }

    /// What an agent that is not at rest does next: the only way to the start of a queued prompt.
    pub(super) fn advance_pass(&mut self, pane: &str) -> Result<()> {
        let revision = self.agents.require(pane)?.idle.revision();
        if !self.check_agent_deadlines(pane)? {
            return Ok(());
        }
        self.advance_agent(pane)?;
        self.flush_agent_outbox(pane)?;
        self.settle_agent(pane, revision)
    }

    pub(crate) fn restart_after_probe(&mut self, pane: &str) -> Result<()> {
        // What the old process asked is not answered to the new one, nor run again for it.
        super::reset::decide_open_requests(self, pane)?;
        let saved = self.pane(pane)?.stored.clone();
        let retire_instance = saved.instance_id.clone().zip(saved.supervisor_id.clone());
        let replaced = saved.instance_id;
        if let Some(instance_id) = &replaced {
            // The retirement ledger below holds the process until it is closed; the new one
            // starts after the close has been sent, not beside it.
            self.close_process(instance_id);
        }
        let mut saved = self.pane(pane)?.stored.clone();
        let mut state = self.agent_state(pane)?;
        super::reset::next_process(&mut saved, self.pane(pane)?.screen.next_offset())?;
        state.client = Default::default();
        state.initialized = None;
        // What the person chose stays, as in any other restart, until the new process names its own.
        // (Those of an agent that had stopped were closed then.)
        let idle = &self.agents.require(pane)?.idle;
        let terminals = std::mem::take(&mut state.terminals).into_values();
        state.retired_processes.extend(
            terminals
                .filter_map(|terminal| terminal.retirement())
                .filter(|process| !idle.already_closed(&process.instance_id)),
        );
        state.probe_session_id = None;
        state.probe_options = Default::default();
        state.probe_started_ms = None;
        state.acknowledged_offset = 0;
        state.discard_until_newline = false;
        state.forget_open_messages();
        state.replay_role = None;
        state.release_held_updates();
        state.phase = Phase::Initializing;
        let mut remove_attention = Vec::new();
        if saved.pane.state == PaneState::Dead {
            saved.pane.state = PaneState::Starting;
            saved.pane.phrase = "Starting agent session".into();
            remove_attention.push(format!("{pane}:stopped"));
        }
        self.commit_agent(
            saved,
            state,
            Changes {
                retire_instance,
                clear_replay: true,
                remove_attention,
                ..Changes::default()
            },
            None,
            json!({}),
        )?;
        errors::invariant(
            self.agents.get_mut(pane),
            "Agent runtime disappeared during restart",
        )?
        .decoder = Decoder::new(0);
        self.spawn_after(pane, replaced.as_deref())
    }

    fn advance_agent(&mut self, pane: &str) -> Result<()> {
        self.poll_agent_authentication(pane)?;
        self.run_native_files(pane)?;
        self.run_native_terminals(pane)?;
        let mut state = self.agent_state(pane)?;
        match state.phase {
            // The switch replaces this process, or gives the pane back and it restarts then.
            Phase::RestartAfterProbe if state.harness_switch.is_some() => return Ok(()),
            Phase::RestartAfterProbe => return self.restart_after_probe(pane),
            Phase::Ready if state.needs_configuration() => {
                return self.configure_initial_agent(pane);
            }
            _ => {}
        }
        if state.harness_switch.is_none()
            && state
                .probe_started_ms
                .is_some_and(|start| self.wait_elapsed(pane, "probe", start, PROBE_DEADLINE_MS))
        {
            return self.restart_after_stalled_probe(pane, state);
        }
        self.decide_open_questions(pane, &mut state)?;
        self.start_next_prompt(pane, state)
    }

    /// The probe went quiet: records what it did not answer as inconclusive and restarts.
    fn restart_after_stalled_probe(&mut self, pane: &str, mut state: State) -> Result<()> {
        let mut changes = Changes::default();
        for method in responses::PROBED_METHODS {
            if self
                .store
                .agent_probe(&state.fingerprint, method)
                .map_err(errors::storage)?
                .is_none()
            {
                changes.probes.push(ProbeCapability {
                    method: method.into(),
                    result: ProbeResult::Inconclusive,
                    checked_at: self.timestamp(),
                });
            }
        }
        state.phase = Phase::RestartAfterProbe;
        self.commit_agent(
            self.pane(pane)?.stored.clone(),
            state,
            changes,
            None,
            json!({}),
        )?;
        self.restart_after_probe(pane)
    }

    /// Answers the open questions that a rule decides or whose time ran out.
    pub(super) fn decide_open_questions(&mut self, pane: &str, state: &mut State) -> Result<()> {
        let open = self
            .store
            .agent_open_requests(pane)
            .map_err(errors::storage)?;
        // A file request whose work runs, or waits behind it, is answered by that work.
        let files = self.file_work_of(pane)?;
        for request in &open {
            if files != FileWork::Idle && request.method.starts_with("fs/") {
                if files == FileWork::Stuck {
                    self.answer_stuck_file_request(request)?;
                }
                continue;
            }
            let selected = questions::automatic(state, request, &self.pane(pane)?.stored.pane.cwd)?;
            let expired = request.expires_ms <= self.now_ms();
            if !expired && selected.is_none() {
                continue;
            }
            let mut changes = Changes::default();
            questions::decision(
                state,
                request,
                questions::Decision {
                    option: if expired { None } else { selected.as_deref() },
                    fields: None,
                    by: if expired { "system" } else { "rule" },
                    expired,
                    timestamp: &self.timestamp(),
                },
                &mut changes,
            )?;
            self.commit_agent(
                self.pane(pane)?.stored.clone(),
                state.clone(),
                changes,
                None,
                json!({}),
            )?;
        }
        Ok(())
    }

    /// Sends the next queued prompt, and shows the pane as working while one is active.
    fn start_next_prompt(&mut self, pane: &str, mut state: State) -> Result<()> {
        let mut saved = self.pane(pane)?.stored.clone();
        // The hold of a draft whose reports stopped ends with this pass.
        let hold_ended = state.expire_draft(self.now_ms());
        let (open, next) = next_prompt(
            &self.store,
            self.clock.as_ref(),
            pane,
            saved.pane.generation,
            &mut state,
        )?;
        let contents = match &next {
            None => Vec::new(),
            Some(prompt) => {
                let generation = saved.pane.generation;
                match prompt_files::contents(self, (pane, generation), &state, prompt)? {
                    Some(contents) => contents,
                    // Nothing changed yet: the prompt is still the next one of the queue.
                    None => return Ok(()),
                }
            }
        };
        let human_open = open.iter().any(|r| questions::asks_the_person(&r.method));
        if !human_open && saved.pane.state == PaneState::WaitingForYou && state.active.is_some() {
            super::show_working(&mut saved.pane);
            self.commit_agent(
                saved.clone(),
                state.clone(),
                Changes::default(),
                None,
                json!({}),
            )?;
        }
        let Some(prompt) = next else {
            if hold_ended {
                super::draft::commit_ended(self, pane, state)?;
            }
            return Ok(());
        };
        let session = state
            .session_id
            .clone()
            .ok_or_else(|| errors::internal("Ready agent has no session"))?;
        let mut changes = Changes::default();
        // The prompt left the queue when it became active; clients drop its queued row now.
        changes
            .events
            .push(super::methods::queued(pane, &state, self.now_ms(), None)?);
        sign_in::record_started(&mut state, saved.pane.generation, &prompt, &mut changes)?;
        let payload =
            prompt_files::payload(&state, &session, &prompt, &saved.pane.name, &contents)?;
        let payload = super::persona::ahead_of(
            &self.store,
            &mut state,
            (&saved.pane.workspace_id, &prompt.prompt_id),
            payload,
        )?;
        responses::call(
            &mut state,
            &mut changes,
            "session/prompt",
            payload,
            &Purpose::identified(&prompt.prompt_id),
            self.now_ms(),
        )?;
        super::show_working(&mut saved.pane);
        self.commit_agent(saved, state, changes, None, json!({}))?;
        Ok(())
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod pane_tests;
