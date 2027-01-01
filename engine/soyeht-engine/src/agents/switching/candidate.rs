//! The candidate process of a harness switch: spawning it, opening its session and
//! applying the requested configuration.

use super::*;
use soyeht_acp::rpc::Batch;

impl Core {
    /// Takes the records of one read of the candidate's output, and the next step. `true` when the
    /// switch has committed.
    pub(super) fn apply_candidate_records(
        &mut self,
        pane: &str,
        next_name: &str,
        params: &PaneHarnessSwitchParams,
        candidate: &mut Candidate,
        batch: Batch,
    ) -> Result<bool> {
        if let CandidatePhase::Continuing(turn) = &candidate.phase {
            if !acceptance::took_the_package(&candidate.state, batch)? {
                return Ok(false);
            }
            let turn = turn.clone();
            self.commit_switch_candidate(pane, next_name, candidate, Some(turn))?;
            return Ok(true);
        }
        let mut answered = false;
        let mut requested = None;
        for record in batch.records {
            match record.message {
                message @ Message::Response { .. } if !answered => {
                    answered = true;
                    let (call, response) = candidate
                        .state
                        .client
                        .response(message)
                        .map_err(native_error)?;
                    requested =
                        self.advance_candidate_response(params, candidate, call, response)?;
                }
                Message::Notification { method, params } => {
                    if method == session::UPDATE {
                        candidate.take_update(params)?;
                    }
                }
                Message::Request { .. } | Message::Response { .. } => {
                    return Err(errors::harness_unavailable(
                        "The selected harness sent unexpected startup traffic",
                    ));
                }
            }
            candidate.consumed = record.to_seq;
        }
        if let Some(error) = batch.error {
            return Err(native_error(error));
        }
        // Only now: an update that came with the answer may have moved the mode, which the
        // ceiling of the pane is checked against before the package is sent.
        match requested {
            Some(requested) => self.configure_or_continue(pane, next_name, candidate, requested),
            None => Ok(false),
        }
    }

    /// Takes the answer to a request of the handshake. `None` when it led to the next request;
    /// else the session is open and these options are left to ask for before the continuation
    /// package, once the rest of what was read has been taken in ([`Core::configure_or_continue`]).
    pub(super) fn advance_candidate_response(
        &mut self,
        params: &PaneHarnessSwitchParams,
        candidate: &mut Candidate,
        call: soyeht_acp::client::Call,
        response: std::result::Result<Value, soyeht_acp::RpcError>,
    ) -> Result<Option<Vec<(String, String)>>> {
        match &candidate.phase {
            CandidatePhase::Initializing if call.context == "switch:initialize" => {
                let value = response.map_err(candidate_rpc_error)?;
                let initialized = session::Initialization::parse(&value).map_err(native_error)?;
                candidate.state.fingerprint = session::fingerprint(
                    &candidate.state.binary_digest,
                    &initialized.version,
                    &json!(candidate.state.launch),
                )
                .map_err(native_error)?;
                // A harness that asks every process for `authenticate` cannot open the session
                // before the method the person chose for it has been answered.
                let method = harness_sign_in::method_to_send(
                    &self.store,
                    &candidate.state.launch.id,
                    &initialized,
                )?;
                candidate.state.initialized = Some(initialized);
                let Some(method) = method else {
                    self.open_candidate_session(candidate)?;
                    return Ok(None);
                };
                let request = candidate
                    .state
                    .client
                    .request(
                        "authenticate",
                        json!({"methodId":method}),
                        "switch:auth",
                        self.now_ms() as u64,
                    )
                    .map_err(native_error)?;
                candidate.queue(request);
                candidate.phase = CandidatePhase::Authenticating;
                Ok(None)
            }
            CandidatePhase::Authenticating if call.context == "switch:auth" => {
                if let Err(error) = response {
                    candidate.sign_in_refused = true;
                    return Err(candidate_rpc_error(error));
                }
                self.open_candidate_session(candidate)?;
                Ok(None)
            }
            CandidatePhase::Opening if call.context == "switch:open" => {
                let value = response.map_err(candidate_rpc_error)?;
                candidate.state.session_id =
                    Some(session::session_id(&value).map_err(native_error)?);
                let options = Options::from_response(&value).map_err(native_error)?;
                if let Some(mode) = candidate.default_mode.take().filter(|mode| {
                    options.offers_mode(mode)
                        && !candidate
                            .state
                            .mode
                            .as_deref()
                            .is_some_and(|kept| options.offers_mode(kept))
                }) {
                    candidate.state.mode = Some(mode);
                }
                crate::agents::configuration::open_session(&mut candidate.state, options)?;
                candidate.sort_held_updates()?;
                Ok(Some(requested_options(params, &candidate.state)))
            }
            CandidatePhase::Configuring {
                option_id,
                desired,
                remaining,
            } if call.context == "switch:config" => {
                let value = response.map_err(candidate_rpc_error)?;
                let options = candidate
                    .state
                    .options
                    .confirmed(Some(&call.method), option_id, desired, &value)
                    .map_err(native_error)?;
                let config = options.asked(Some(&call.method), option_id).to_owned();
                crate::agents::configuration::confirmed(&mut candidate.state, options, &config);
                Ok(Some(remaining.clone()))
            }
            _ => Err(errors::harness_unavailable(
                "The selected harness answered out of order",
            )),
        }
    }

    /// Asks for the next of the options `requested`; with none left, gives the package.
    pub(super) fn configure_or_continue(
        &mut self,
        pane: &str,
        next_name: &str,
        candidate: &mut Candidate,
        requested: Vec<(String, String)>,
    ) -> Result<bool> {
        if self.send_next_candidate_option(candidate, requested)? {
            return Ok(false);
        }
        self.begin_continuation_or_commit(pane, next_name, candidate)
    }

    fn open_candidate_session(&mut self, candidate: &mut Candidate) -> Result<()> {
        let servers = if candidate.state.mcp_enabled {
            vec![crate::agents::mcp::declaration(
                &self.store,
                &self.directory,
                &candidate.state,
                &candidate.saved,
            )?]
        } else {
            Vec::new()
        };
        let persona = crate::agents::persona::text(
            &self.store,
            &candidate.state,
            &candidate.saved.pane.workspace_id,
        )?;
        let request = candidate
            .state
            .client
            .request(
                "session/new",
                crate::agents::opening::parameters(
                    &self.directory,
                    &candidate.state,
                    persona.as_deref(),
                    soyeht_acp::client::new_session_with_mcp(&candidate.saved.pane.cwd, &servers),
                )?,
                "switch:open",
                self.now_ms() as u64,
            )
            .map_err(native_error)?;
        candidate.queue(request);
        candidate.phase = CandidatePhase::Opening;
        Ok(())
    }

    /// Everything the candidate process needs, built under the lock: what it will be saved as,
    /// its state, and the request that starts it. The process itself is started by the job
    /// [`Core::begin_candidate_spawn`] sends, off the lock.
    pub(super) fn draft_switch_candidate(
        &mut self,
        pane: &str,
        launch: &soyeht_protocol::HarnessLaunch,
        binary_digest: &str,
    ) -> Result<(Draft, Spawn)> {
        let original = self.agent_state(pane)?;
        let checkpoint = errors::invariant(
            original.harness_switch.clone(),
            "Harness switch checkpoint disappeared",
        )?;
        let old_saved = self.pane(pane)?.stored.clone();
        let new_generation = old_saved
            .pane
            .generation
            .checked_add(1)
            .ok_or_else(|| errors::internal("Pane generation exhausted"))?;
        let mut saved = old_saved.clone();
        saved.pane.generation = new_generation;
        saved.instance_key = checkpoint.candidate_instance_key.clone();
        saved.instance_id = None;
        saved.supervisor_id = None;
        saved.pane.pid = None;
        saved.sequence_base = self.pane(pane)?.screen.next_offset();
        let mut state = State::new(launch.clone(), binary_digest.to_owned(), None)?;
        state.mode = original.mode.clone();
        state.mode_ceiling = original.mode_ceiling.clone();
        state.internal_continuation = Some(InternalContinuation::default());
        // The avatar stays the avatar through a switch of the harness it thinks with.
        state.avatar = original.avatar;
        state.binding = original.binding.clone();
        state.mcp_role = original.mcp_role.clone();
        state.mcp_enabled = original.mcp_enabled;
        state.adopt_queue(&original);
        state.queue_paused = checkpoint.previous_queue_paused;
        state.next_message_seq = original.next_message_seq;
        state.has_finished_turn = original.has_finished_turn;
        let spawn = Spawn {
            instance_key: checkpoint.candidate_instance_key,
            generation: new_generation,
            kind: ProcessKind::PipesAcp,
            cwd: crate::agents::adapter_directory::start_in(
                &self.directory,
                crate::agents::package_runner::starts_in_engine_folder(launch),
                &saved.pane.cwd,
            ),
            argv: std::iter::once(launch.command.clone())
                .chain(launch.args.clone())
                .collect(),
            env: crate::agents::environment::launch_environment_with(launch.environment.as_deref()),
            cols: saved.pane.cols as u16,
            rows: saved.pane.rows as u16,
        };
        let initialize = state
            .client
            .request(
                "initialize",
                soyeht_acp::client::initialize_params(),
                "switch:initialize",
                self.now_ms() as u64,
            )
            .map_err(native_error)?;
        let draft = Draft {
            saved,
            state,
            default_mode: crate::settings::default_agent_mode(&self.store, &launch.id)?,
            initialize,
        };
        Ok((draft, spawn))
    }

    pub(super) fn send_next_candidate_option(
        &mut self,
        candidate: &mut Candidate,
        mut requested: Vec<(String, String)>,
    ) -> Result<bool> {
        while !requested.is_empty() {
            let (public_name, requested_value) = requested.remove(0);
            let option = crate::agents::configuration::requested_option(
                &candidate.state.options,
                &public_name,
            )
            .cloned()
            .ok_or_else(|| {
                errors::harness_unavailable(format!(
                    "The selected harness does not offer {public_name}"
                ))
            })?;
            let desired = ConfigValue::V0(requested_value);
            let session_id = errors::invariant(
                candidate.state.session_id.as_deref(),
                "Candidate configuration has no session",
            )?;
            let Some((method, params)) = candidate
                .state
                .options
                .request(session_id, &option.id, &desired)
                .map_err(native_error)?
            else {
                crate::agents::configuration::apply_client_option(
                    &mut candidate.state,
                    &option.id,
                    &desired,
                )?;
                continue;
            };
            let request = candidate
                .state
                .client
                .request(method, params, "switch:config", self.now_ms() as u64)
                .map_err(native_error)?;
            candidate.queue(request);
            candidate.phase = CandidatePhase::Configuring {
                option_id: option.id,
                desired,
                remaining: requested,
            };
            return Ok(true);
        }
        Ok(false)
    }
}

impl Candidate {
    /// Holds `message` for the next step's job to write to the candidate's process.
    pub(super) fn queue(&mut self, message: Message) {
        self.outgoing = Some(message);
    }
}

/// Decodes what a read of the candidate's output found, under the lock.
pub(super) fn decode_candidate_output(
    candidate: &mut Candidate,
    output: soyeht_ptyd::wire::Output,
) -> Result<Batch> {
    let bytes = STANDARD
        .decode(output.bytes)
        .map_err(|_| errors::ptyd_unavailable("Invalid candidate output encoding"))?;
    if output.next_seq != output.from_seq + bytes.len() as u64 {
        return Err(errors::ptyd_unavailable(
            "Candidate output offsets disagree",
        ));
    }
    // A process that is gone took nothing on, whatever it said before it went.
    if output.exited {
        return Err(errors::harness_unavailable(
            "The selected harness exited during startup",
        ));
    }
    if bytes.is_empty() {
        return Ok(Batch::default());
    }
    candidate.raw_output.extend_from_slice(&bytes);
    decode(&mut candidate.decoder, output.from_seq, &bytes).map_err(native_error)
}

/// Writes `message` to the process `instance_id`, a page at a time, and reads nothing. It waits
/// for the supervisor: it runs off the Core lock. The operation keys it used come back with the
/// result, so the caller can confirm them under the lock.
pub(super) fn write_candidate(
    supervisor: &Supervisor,
    instance_id: &str,
    message: &Message,
) -> (Vec<String>, Result<()>) {
    let mut keys = Vec::new();
    let encoded = match message.encode() {
        Ok(encoded) => encoded,
        Err(error) => return (keys, Err(native_error(error))),
    };
    let mut offset = 0;
    while offset < encoded.len() {
        let end = (offset + limits::TERMINAL_PAYLOAD_BYTES).min(encoded.len());
        let bytes = &encoded[offset..end];
        let operation_key = format!("switch-input:{}", Uuid::new_v4());
        keys.push(operation_key.clone());
        let accepted = match supervisor.call(Request::Input {
            instance_id: instance_id.into(),
            bytes: STANDARD.encode(bytes),
            operation_key,
            fingerprint: format!("{:x}", Sha256::digest(bytes)),
        }) {
            Ok(Response::Accepted { bytes }) => bytes,
            Ok(_) => {
                return (
                    keys,
                    Err(errors::ptyd_unavailable("Invalid candidate input receipt")),
                );
            }
            Err(error) => return (keys, Err(error)),
        };
        if accepted == 0 || accepted > bytes.len() {
            return (
                keys,
                Err(errors::ptyd_unavailable(
                    "Candidate did not accept its complete input",
                )),
            );
        }
        offset += accepted;
    }
    (keys, Ok(()))
}

/// Reads the candidate's output from `from`: the first check of a read, off the Core lock.
pub(super) fn read_candidate(
    supervisor: &Supervisor,
    instance_id: &str,
    from: u64,
) -> Result<soyeht_ptyd::wire::Output> {
    let Response::Output(output) = supervisor.call(Request::Drain {
        instance_id: instance_id.to_owned(),
        from_seq: from,
    })?
    else {
        return Err(errors::ptyd_unavailable(
            "Invalid candidate output response",
        ));
    };
    if output.from_seq != from || output.gap.is_some() {
        return Err(errors::ptyd_unavailable(
            "Candidate output is discontinuous",
        ));
    }
    Ok(output)
}
