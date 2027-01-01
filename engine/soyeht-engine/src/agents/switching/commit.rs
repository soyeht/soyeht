//! Ending a harness switch: the continuation package, the commit, and the failure paths.

use super::*;
use crate::agents::{
    configuration::MODE_CEILING_STOP,
    continuation::{self, PROMPT_PREFIX},
    mode_ceiling::Verdict,
    purpose::Purpose,
    sign_in,
};

impl Core {
    pub(super) fn begin_continuation_or_commit(
        &mut self,
        pane: &str,
        next_name: &str,
        candidate: &mut Candidate,
    ) -> Result<bool> {
        // The continuation package is a prompt turn: it never runs in a mode above the ceiling
        // of the agent that started the pane.
        if !self.hold_candidate_ceiling(candidate)? {
            return Ok(false);
        }
        let original = self.agent_state(pane)?;
        let Some((package, carried)) = self.continuation_package(pane, &original, next_name)?
        else {
            self.commit_switch_candidate(pane, next_name, candidate, None)?;
            return Ok(true);
        };
        if let Some(continuation) = candidate.state.internal_continuation.as_mut() {
            continuation.record_prompt(&package);
        }
        let session_id = errors::invariant(
            candidate.state.session_id.as_deref(),
            "Candidate continuation has no session",
        )?;
        // The call has the context of the prompt it carries from the start, so that the driver of
        // the pane recognizes the answer to it once the switch has committed.
        let prompt = PromptItem {
            prompt_id: format!("{PROMPT_PREFIX}{}", Uuid::new_v4()),
            text: package,
            origin: PromptOrigin::Automatic,
            status: PromptStatus::Active,
            queued_at: self.timestamp(),
            generation: Some(candidate.saved.pane.generation),
            attachments: None,
            agent_message: None,
        };
        let sent_at_ms = self.now_ms();
        let request = candidate
            .state
            .client
            .request(
                "session/prompt",
                soyeht_acp::client::prompt(session_id, &prompt.text),
                &Purpose::identified(&prompt.prompt_id).context(),
                sent_at_ms as u64,
            )
            .map_err(native_error)?;
        candidate.queue(request);
        candidate.phase = CandidatePhase::Continuing(FirstTurn {
            prompt,
            carried,
            sent_at_ms,
        });
        Ok(false)
    }

    /// Checks the mode the candidate session runs against the ceiling the pane carries.
    /// `false` when the candidate was asked for a mode within it and the check resumes once
    /// the harness confirms; an error, which ends the switch, when no mode of the harness is.
    pub(super) fn hold_candidate_ceiling(&mut self, candidate: &mut Candidate) -> Result<bool> {
        loop {
            let Some(mut ceiling) = candidate.state.mode_ceiling.take() else {
                return Ok(true);
            };
            let verdict = ceiling.verdict(&candidate.state, None);
            candidate.state.mode_ceiling = Some(ceiling);
            match verdict {
                Verdict::Within => return Ok(true),
                Verdict::Stop => return Err(errors::harness_unavailable(MODE_CEILING_STOP)),
                Verdict::Switch(mode) => {
                    if self.send_next_candidate_option(
                        candidate,
                        vec![(crate::agents::configuration::MODE_KEY.into(), mode)],
                    )? {
                        return Ok(false);
                    }
                }
            }
        }
    }

    /// Makes the candidate the pane's agent. With a `first_turn` the pane is working on it from
    /// here on, and the driver reads the candidate's output from the end of what the switch took
    /// in: the record that showed the package was taken is the first one it applies.
    pub(super) fn commit_switch_candidate(
        &mut self,
        pane: &str,
        next_name: &str,
        candidate: &mut Candidate,
        first_turn: Option<FirstTurn>,
    ) -> Result<()> {
        // What the old harness still asked is not answered to the new one.
        crate::agents::reset::decide_open_requests(self, pane)?;
        let original = self.agent_state(pane)?;
        let checkpoint = errors::invariant(
            original.harness_switch.clone(),
            "Harness switch checkpoint disappeared before commit",
        )?;
        let old_saved = self.pane(pane)?.stored.clone();
        let session_id = errors::invariant(
            candidate.state.session_id.clone(),
            "Candidate session did not open",
        )?;
        let carried = first_turn.as_ref().map(|turn| turn.carried.as_slice());
        self.carry_queue(candidate, &original, carried)?;
        // The original may have written to the transcript since the candidate was drafted.
        candidate.state.next_message_seq = original
            .next_message_seq
            .max(candidate.state.next_message_seq);
        candidate.state.harness_switch = None;
        let avatar_choice = crate::avatars::Choice::of(&candidate.state, &checkpoint);
        candidate.state.requested_options.clear();
        candidate.state.acknowledged_offset = candidate.consumed;
        candidate.state.phase = Phase::Ready;
        crate::agents::configuration::keep_harness_mode(&mut candidate.state);
        self.fill_committed_pane(
            pane,
            next_name,
            candidate,
            &old_saved,
            &original,
            first_turn.is_some(),
        );
        candidate
            .state
            .retired_processes
            .extend(retired_process(&old_saved));
        let marker_message =
            transcript::handover(&mut candidate.state, candidate.saved.pane.generation)?;
        let marker_seq = marker_message.seq.clone();
        let result = json!({
            "paneId":pane,"fromHarness":checkpoint.from_harness,
            "toHarness":checkpoint.to_harness,"newSessionId":session_id,"markerSeq":marker_seq,
        });
        let mut changes = Changes {
            events: super::queue_released(pane, &checkpoint, &mut candidate.state),
            completed_user: Some(Completion {
                user: checkpoint.user,
                result: Ok(result.clone()),
            }),
            retire_instance: old_saved
                .instance_id
                .clone()
                .zip(old_saved.supervisor_id.clone()),
            ..Changes::default()
        };
        // The generic pane.update event cannot carry TranscriptKind::Handover.
        // The client reloads the typed transcript on pane.harness_switch_done.
        changes.messages.push(marker_message);
        crate::agents::carried::record(
            &mut candidate.state,
            candidate.saved.pane.generation,
            &mut changes,
        )?;
        changes
            .events
            .push((event::PANE_HARNESS_SWITCH_DONE.into(), result));
        crate::agents::held_updates::apply_held(
            &self.store,
            pane,
            candidate.saved.pane.generation,
            &mut candidate.state,
            &self.timestamp(),
            &mut changes,
        )?;
        if let Some(turn) = first_turn {
            candidate.state.active = Some(turn.prompt);
            candidate.state.active_output_observed = false;
            candidate.state.active_silent_since_ms = Some(turn.sent_at_ms);
        }
        self.hooks.before_switch_commit(
            self.panes
                .get_mut(pane)
                .ok_or_else(|| errors::internal("Candidate pane disappeared before commit"))?,
        )?;
        // The original process can emit output while its replacement starts.
        // Anchor the candidate generation only after that output is ingested;
        // the base captured at spawn is necessarily stale in that case.
        candidate.saved.sequence_base = self.pane(pane)?.screen.next_offset();
        self.commit_agent(
            candidate.saved.clone(),
            candidate.state.clone(),
            changes,
            None,
            json!({}),
        )?;
        if let Some(choice) = avatar_choice {
            crate::avatars::follow_switch(self, &candidate.saved.pane.workspace_id, choice);
        }
        self.follow_candidate_output(pane, candidate)
    }

    /// What the pane shows once `candidate` is its agent.
    fn fill_committed_pane(
        &self,
        pane: &str,
        next_name: &str,
        candidate: &mut Candidate,
        old_saved: &crate::model::StoredPane,
        original: &State,
        working: bool,
    ) {
        candidate.saved.instance_id = Some(candidate.instance.instance_id.clone());
        candidate.saved.supervisor_id = Some(candidate.instance.supervisor_id.clone());
        candidate.saved.pane.pid = Some(candidate.instance.pid);
        candidate.saved.pane.source = StateSource::Protocol;
        candidate.saved.pane.confidence = 1.0;
        if working {
            crate::agents::show_working(&mut candidate.saved.pane);
        } else {
            candidate.saved.pane.state = PaneState::Idle;
            candidate.saved.pane.phrase = format!("Restarted with {next_name}");
        }
        // Keep a name the user chose, including one set while the switch ran;
        // a default name follows the harness.
        candidate.saved.pane.name =
            if naming::is_default_name(&old_saved.pane.name, &original.launch) {
                self.default_agent_name(
                    &old_saved.pane.workspace_id,
                    naming::harness_label(&candidate.state.launch),
                    Some(pane),
                )
            } else {
                old_saved.pane.name.clone()
            };
    }

    /// The committed candidate is the pane's agent: gives its driver the output from the end of what
    /// the switch took in.
    fn follow_candidate_output(&mut self, pane: &str, candidate: &mut Candidate) -> Result<()> {
        self.agents
            .get_mut(pane)
            .ok_or_else(|| errors::internal("Candidate runtime disappeared after commit"))?
            .decoder = Decoder::new(candidate.consumed);
        if !candidate.raw_output.is_empty() {
            self.panes
                .get_mut(pane)
                .ok_or_else(|| errors::internal("Candidate pane disappeared after commit"))?
                .screen
                .append_data_deferred(
                    candidate.saved.sequence_base,
                    std::mem::take(&mut candidate.raw_output),
                )?;
            crate::terminal_writes::owe(self, pane);
        }
        self.acknowledge_agent(pane);
        Ok(())
    }

    /// The queue of the pane the candidate replaces, less what the continuation took in, which
    /// waits for the turn that answers it (`agents::carried`), and any waiting package that only
    /// repeats the conversation when a new package replaces it. A harness with no system prompt
    /// of its own is owed the avatar's persona by its next prompt.
    pub(super) fn carry_queue(
        &self,
        candidate: &mut Candidate,
        original: &State,
        carried: Option<&[String]>,
    ) -> Result<()> {
        candidate.state.adopt_queue(original);
        if let Some(carried) = carried {
            candidate.state.carry(carried)?;
            let replaced: Vec<String> = candidate
                .state
                .queue
                .iter()
                .filter(|prompt| {
                    continuation::is_package(&prompt.prompt_id)
                        && !continuation::is_move_prompt(&prompt.prompt_id)
                })
                .map(|prompt| prompt.prompt_id.clone())
                .collect();
            for id in replaced {
                candidate.state.remove(&id)?;
            }
        }
        crate::agents::persona::mark_pending(&mut candidate.state);
        Ok(())
    }

    /// The package takes in the messages that wait, so the new session answers them. Messages an
    /// interruption was holding stay queued and paused: the person chose to hold them, and a switch
    /// does not release that choice.
    fn continuation_package(
        &self,
        pane: &str,
        state: &State,
        next_name: &str,
    ) -> Result<Option<(String, Vec<String>)>> {
        let held = state
            .harness_switch
            .as_ref()
            .is_some_and(|checkpoint| checkpoint.previous_queue_paused);
        super::super::handover::package(
            &self.store,
            pane,
            &self.pane(pane)?.stored.pane.cwd,
            state,
            next_name,
            !held,
        )
    }

    pub(super) fn restore_failed_switch(
        &mut self,
        pane: &str,
        reason: &str,
        sign_in: Option<SignInChange>,
    ) -> Result<()> {
        let mut state = self.agent_state(pane)?;
        let checkpoint = errors::invariant(
            state.harness_switch.take(),
            "Failed harness switch has no checkpoint",
        )?;
        let released = super::queue_released(pane, &checkpoint, &mut state);
        let mut saved = self.pane(pane)?.stored.clone();
        let (outcome, restored) = restore_original_pane(&state, &mut saved);
        let target = if checkpoint.to_name.is_empty() {
            &checkpoint.to_harness
        } else {
            &checkpoint.to_name
        };
        let marker_message = transcript::new_message(
            &mut state,
            saved.pane.generation,
            TranscriptRole::System,
            TranscriptKind::System,
            format!("The switch to {target} failed. {outcome}"),
            true,
        )?;
        let mut changes = Changes {
            events: released,
            completed_user: Some(Completion {
                user: checkpoint.user,
                result: Err(errors::wire(errors::harness_switch_failed(reason))),
            }),
            sign_in,
            ..Changes::default()
        };
        transcript::put(&mut changes, pane, marker_message, "agent_message_chunk")?;
        changes.events.push((
            event::PANE_HARNESS_SWITCH_FAILED.into(),
            json!({"paneId":pane,"fromHarness":checkpoint.from_harness,
                "toHarness":checkpoint.to_harness,"reason":reason,"restored":restored}),
        ));
        self.commit_agent(saved, state, changes, None, json!({}))?;
        Ok(())
    }

    pub(super) fn retire_failed_candidate(
        &mut self,
        pane: &str,
        instance: &Instance,
    ) -> Result<()> {
        // The ledger holds the process until the tick has closed it.
        let mut state = self.agent_state(pane)?;
        state.retired_processes.push(RetiredAgentProcess {
            instance_key: instance.spawn.instance_key.clone(),
            instance_id: instance.instance_id.clone(),
            supervisor_id: instance.supervisor_id.clone(),
        });
        self.commit_agent(
            self.pane(pane)?.stored.clone(),
            state,
            Changes::default(),
            None,
            json!({}),
        )?;
        Ok(())
    }
}

/// What becomes of the original pane when a switch fails: its state and phrase, the
/// sentence that follows "The switch to {target} failed.", and whether its session was restored.
fn restore_original_pane(
    state: &State,
    saved: &mut crate::model::StoredPane,
) -> (&'static str, bool) {
    match state.phase {
        Phase::Ready => {
            saved.pane.state = if state.active.is_some() {
                PaneState::Working
            } else {
                PaneState::Idle
            };
            saved.pane.phrase = "Original agent session restored".into();
            ("The original agent session is still running.", true)
        }
        Phase::Faulted => {
            saved.pane.state = PaneState::Dead;
            ("The original agent session has stopped.", false)
        }
        Phase::NeedsLogin => {
            saved.pane.state = PaneState::Starting;
            saved.pane.phrase = sign_in::phrase(state).into();
            ("The original agent session requires sign-in.", false)
        }
        _ => {
            saved.pane.state = PaneState::Starting;
            saved.pane.phrase = "Starting agent session".into();
            ("The original agent session is still starting.", false)
        }
    }
}

/// The process a pane ran, for the ledger that holds it until the tick has closed it.
fn retired_process(saved: &crate::model::StoredPane) -> Option<RetiredAgentProcess> {
    saved
        .instance_id
        .clone()
        .zip(saved.supervisor_id.clone())
        .map(|(instance_id, supervisor_id)| RetiredAgentProcess {
            instance_key: saved.instance_key.clone(),
            instance_id,
            supervisor_id,
        })
}

#[cfg(test)]
mod tests {
    use super::super::tests::{arm_switch, await_switch_result, candidate_with, events_named};
    use super::*;
    use crate::ports::StorePort;
    use soyeht_store::agents::NativeRequest;

    #[test]
    fn committing_a_switch_settles_open_requests_of_the_previous_generation() {
        let (mut core, directory) = crate::test_panes::core_with_agent(&[]);
        let request = NativeRequest {
            request_id: "switch-req".into(),
            pane_id: "agent".into(),
            generation: 1,
            source_seq: 1,
            native_id: json!(1),
            method: "session/request_permission".into(),
            params: json!({"title": "Allow"}),
            public: json!({"requestId": "switch-req", "paneId": "agent", "expiresAt": "fixed"}),
            expires_ms: 1_000,
            result: None,
        };
        StorePort::mutate(&mut core.store, "test", "seed-req", "seed-req", |tx| {
            soyeht_store::agents::receive(tx, &request)?;
            Ok((json!({}), Vec::new()))
        })
        .unwrap();
        arm_switch(&mut core, Instant::now() + SWITCH_TIMEOUT);
        await_switch_result(&mut core);
        let mut saved = core.panes["agent"].stored.clone();
        saved.pane.generation = 2;
        let mut state = core.agents.agent("agent").state.clone();
        state.session_id = Some("candidate-session".into());
        let mut candidate = candidate_with(saved, state, CandidatePhase::Opening);

        core.commit_switch_candidate("agent", "Other", &mut candidate, None)
            .unwrap();

        assert!(core.store.agent_open_requests("agent").unwrap().is_empty());
        assert!(
            soyeht_store::agents::request(&core.store, "switch-req")
                .unwrap()
                .and_then(|row| row.result)
                .is_some()
        );
        assert_eq!(
            events_named(&mut core, event::PANE_PERMISSION_ANSWERED).len(),
            1
        );
        crate::test_paths::remove_after(core, directory);
    }
}
