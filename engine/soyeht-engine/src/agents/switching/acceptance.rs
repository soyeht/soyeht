//! What the candidate of a harness switch says: the answers of the handshake, the notifications
//! that come with them, and the first sign that it took the continuation package.
//!
//! ACP does not acknowledge a prompt; its response is the end of the whole turn. The candidate has
//! taken the package at the first record that only an agent working on it sends: output of the turn,
//! a request, or the response itself. The switch commits there and takes nothing of that record in,
//! so the driver of the pane applies it like any other. An error response before any of these
//! means the package was refused (no sign-in, no quota), and the original session is restored.

use super::*;
use crate::agents::{held_updates, updates};
use soyeht_acp::{rpc::Record, session::Update};

const SESSION_UPDATE: &str = "session/update";

impl Core {
    /// Takes the records of one read of the candidate's output, and the next step. `true` when the
    /// switch has committed.
    pub(super) fn apply_candidate_records(
        &mut self,
        pane: &str,
        next_name: &str,
        params: &PaneHarnessSwitchParams,
        candidate: &mut Candidate,
        records: Vec<Record>,
    ) -> Result<bool> {
        if let CandidatePhase::Continuing(turn) = &candidate.phase {
            if !took_the_package(&candidate.state, records)? {
                return Ok(false);
            }
            let turn = turn.clone();
            self.commit_switch_candidate(pane, next_name, candidate, Some(turn))?;
            return Ok(true);
        }
        let mut answered = false;
        let mut requested = None;
        for record in records {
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
                    if method == SESSION_UPDATE {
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
        // Only now: an update that came with the answer may have moved the mode, which the
        // ceiling of the pane is checked against before the package is sent.
        match requested {
            Some(requested) => self.configure_or_continue(pane, next_name, candidate, requested),
            None => Ok(false),
        }
    }
}

/// Whether one of `records`, read since the package was written, shows that the candidate took it.
/// An error response before any that does is the refusal of the package.
fn took_the_package(state: &State, records: Vec<Record>) -> Result<bool> {
    for record in records {
        match record.message {
            Message::Request { .. } => return Ok(true),
            message @ Message::Response { .. } => {
                // The driver of the pane takes the response; here only what it says counts.
                let (_, response) = state
                    .client
                    .clone()
                    .response(message)
                    .map_err(native_error)?;
                response.map_err(candidate_rpc_error)?;
                return Ok(true);
            }
            Message::Notification { method, params } => {
                if method == SESSION_UPDATE
                    && session::update(|id| state.owns_session(Some(id)), &params)
                        .map_err(native_error)?
                        .is_some_and(|update| update.is_turn_output())
                {
                    return Ok(true);
                }
            }
        }
    }
    Ok(false)
}

impl Candidate {
    /// Takes an update that came before the package was sent. What says how the session is
    /// configured is applied at once, so the options asked for and the ceiling of the pane are
    /// weighed against the session as it is. The rest (the command list, usage, a greeting) belongs
    /// in the pane, which is still the original agent's: it is held for the commit, as an update
    /// that comes before `session/new` has named its session is held until it has.
    pub(super) fn take_update(&mut self, params: Value) -> Result<()> {
        let session = self.state.session_id.as_deref();
        if session.is_some() && params["sessionId"].as_str() != session {
            return Ok(());
        }
        if session.is_some() {
            let update = session::update(|_| true, &params).map_err(native_error)?;
            match update {
                Some(Update::Configuration(options)) => {
                    return crate::agents::configuration::agent_changed(&mut self.state, options);
                }
                Some(Update::Mode(mode)) => return updates::mode_changed(&mut self.state, mode),
                None => return Ok(()),
                Some(_) => {}
            }
        }
        held_updates::hold(&mut self.state, &params);
        Ok(())
    }

    /// The session has its name now: takes the updates held until then as the ones that follow are.
    pub(super) fn sort_held_updates(&mut self) -> Result<()> {
        for params in std::mem::take(&mut self.state.held_updates) {
            self.take_update(params)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{arm_switch, await_switch_result, candidate_with, events_named};
    use super::*;
    use crate::test_panes::{Answering, core_with_agent, quiet_read};
    use soyeht_ptyd::wire::Output;

    const SESSION: &str = "next-session";
    /// The id the client gives the first call of a session, which here is the one with the package.
    const PACKAGE: &str = "s-1";

    fn update(session: &str, update: Value) -> Value {
        json!({"jsonrpc":"2.0","method":"session/update",
            "params":{"sessionId":session,"update":update}})
    }

    fn says(text: &str) -> Value {
        update(
            SESSION,
            json!({"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":text}}),
        )
    }

    fn uses(tokens: u32) -> Value {
        update(
            SESSION,
            json!({"sessionUpdate":"usage_update","used":tokens,"size":1000}),
        )
    }

    fn asks() -> Value {
        json!({"jsonrpc":"2.0","id":"read-1","method":"fs/read_text_file",
            "params":{"sessionId":SESSION,"path":"/note"}})
    }

    fn lines(messages: &[Value]) -> Vec<u8> {
        messages
            .iter()
            .flat_map(|m| format!("{m}\n").into_bytes())
            .collect()
    }

    /// A switch whose candidate got the package, advanced by one step in which it had sent
    /// `messages`, with its process gone after them if `exited`. `late` puts the step past the
    /// deadline.
    fn step(messages: &[Value], exited: bool, late: bool) -> Core {
        let (mut core, _directory) = core_with_agent(&[]);
        let bytes = lines(messages);
        core.link_supervisor(Box::new(Answering(move |request| {
            Ok(match request {
                Request::Drain { from_seq, .. } => match quiet_read(from_seq) {
                    Response::Output(quiet) => Response::Output(Output {
                        next_seq: from_seq + bytes.len() as u64,
                        end_seq: from_seq + bytes.len() as u64,
                        bytes: STANDARD.encode(&bytes),
                        exited,
                        ..quiet
                    }),
                    other => other,
                },
                _ => Response::Ok,
            })
        })));
        let now = Instant::now();
        let deadline = if late {
            now.checked_sub(Duration::from_secs(1))
                .expect("the clock has run for a second")
        } else {
            now + SWITCH_TIMEOUT
        };
        arm_switch(&mut core, deadline);
        await_switch_result(&mut core);
        let mut state = core.agents.agent("agent").state.clone();
        state.session_id = Some(SESSION.into());
        let sent = state
            .client
            .request(
                "session/prompt",
                soyeht_acp::client::prompt(SESSION, "the package"),
                "prompt",
                0,
            )
            .unwrap();
        assert!(matches!(sent, Message::Request { id, .. } if id == PACKAGE));
        let prompt = PromptItem {
            prompt_id: "continuation:first".into(),
            text: "the package".into(),
            origin: PromptOrigin::Automatic,
            status: PromptStatus::Active,
            queued_at: "now".into(),
            generation: Some(2),
            attachments: None,
            agent_message: None,
        };
        let candidate = candidate_with(
            core.panes["agent"].stored.clone(),
            state,
            CandidatePhase::Continuing(FirstTurn {
                prompt,
                carried: Vec::new(),
                sent_at_ms: 0,
            }),
        );
        core.agents.switch_mut("agent").unwrap().candidate = Some(candidate);
        core.advance_harness_switches().unwrap();
        core
    }

    /// The reason the switch failed for, if it did.
    fn failure(core: &mut Core) -> Option<String> {
        events_named(core, event::PANE_HARNESS_SWITCH_FAILED)
            .first()
            .map(|failed| failed.params["reason"].as_str().unwrap().to_owned())
    }

    fn assert_committed(core: &mut Core) {
        assert_eq!(failure(core), None);
        assert!(!core.agents.has_switches());
        assert_eq!(events_named(core, event::PANE_HARNESS_SWITCH_DONE).len(), 1);
        let pane = &core.panes["agent"].stored.pane;
        assert_eq!(pane.state, PaneState::Working);
        let state = &core.agents.agent("agent").state;
        assert_eq!(
            state
                .active
                .as_ref()
                .map(|prompt| prompt.prompt_id.as_str()),
            Some("continuation:first")
        );
        // The driver reads from the start of what followed the package: nothing of it is lost.
        assert_eq!(state.acknowledged_offset, 0);
    }

    #[test]
    fn output_a_request_or_the_answer_shows_that_the_package_was_taken() {
        for sign in [
            says("On it."),
            asks(),
            json!({"jsonrpc":"2.0","id":PACKAGE,"result":{"stopReason":"end_turn"}}),
        ] {
            let mut core = step(&[uses(1), sign], false, false);
            assert_committed(&mut core);
        }
    }

    #[test]
    fn a_sign_read_after_the_deadline_still_counts() {
        assert_committed(&mut step(&[says("On it.")], false, true));
        assert_committed(&mut step(&[asks()], false, true));
    }

    #[test]
    fn usage_is_no_sign() {
        let mut waiting = step(&[uses(1)], false, false);
        assert_eq!(failure(&mut waiting), None);
        assert!(waiting.agents.has_switches(), "the switch still waits");
        let mut late = step(&[uses(1)], false, true);
        assert!(
            failure(&mut late)
                .unwrap()
                .contains("did not become ready in time")
        );
    }

    #[test]
    fn an_update_the_pane_would_stop_on_restores_the_original_agent() {
        let other = update(
            "another-session",
            json!({"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"Hi"}}),
        );
        assert!(failure(&mut step(&[other], false, false)).is_some());
    }

    #[test]
    fn a_process_that_went_or_an_error_before_any_sign_restores_the_original_agent() {
        let mut gone = step(&[says("On it.")], true, false);
        assert!(
            failure(&mut gone)
                .unwrap()
                .contains("exited during startup")
        );
        let refusal =
            json!({"jsonrpc":"2.0","id":PACKAGE,"error":{"code":-32000,"message":"No quota"}});
        let mut refused = step(&[uses(1), refusal], false, false);
        assert!(failure(&mut refused).unwrap().contains("No quota"));
        for core in [&gone, &refused] {
            assert_eq!(core.panes["agent"].stored.pane.state, PaneState::Idle);
            assert!(core.agents.agent("agent").state.active.is_none());
        }
    }

    #[test]
    fn what_comes_before_the_package_configures_the_candidate_or_waits_for_the_commit() {
        use crate::test_panes::{CODEX_MODES, agent_with_modes};
        let (core, _directory) = core_with_agent(&[]);
        let mut candidate = candidate_with(
            core.panes["agent"].stored.clone(),
            agent_with_modes("codex", "read-only", &CODEX_MODES),
            CandidatePhase::Opening,
        );
        candidate.state.phase = Phase::Opening;
        let params = |session: &str, value: Value| json!({"sessionId":session,"update":value});
        let mode = json!({"sessionUpdate":"current_mode_update","currentModeId":"agent"});
        let commands = json!({"sessionUpdate":"available_commands_update","availableCommands":[]});

        // Nothing says which session these are of, so both wait.
        candidate.state.session_id = None;
        candidate.take_update(params(SESSION, mode)).unwrap();
        candidate.take_update(params(SESSION, commands)).unwrap();
        assert_eq!(candidate.state.held_updates.len(), 2);

        // Named: the mode is the session's at once, and the commands wait for the pane.
        candidate.state.session_id = Some(SESSION.into());
        candidate.sort_held_updates().unwrap();
        assert_eq!(candidate.state.options.current_mode(), Some("agent"));
        assert_eq!(candidate.state.held_updates.len(), 1);

        let other = json!({"sessionUpdate":"current_mode_update","currentModeId":"read-only"});
        candidate
            .take_update(params("another-session", other))
            .unwrap();
        assert_eq!(candidate.state.options.current_mode(), Some("agent"));
    }
}
