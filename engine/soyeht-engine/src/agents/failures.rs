use super::{
    Changes,
    state::{Phase, RetiredAgentProcess, State},
    terminals::Terminal,
    transcript,
};
use crate::{
    core::Core,
    errors::{self, Result},
    model::config_failed,
    ports::StorePort,
};
use serde_json::json;
use soyeht_platform::log;
use soyeht_protocol::{
    AttentionItem, PaneState, StateSource, TranscriptKind, TranscriptRole, TurnStopReason, limits,
};

/// What a move adds to the commit that stops the agent it fences.
pub(crate) struct Fence<'a> {
    /// What the pane says while the agent is gone.
    pub reason: String,
    pub row: soyeht_store::moves::MoveRow,
    pub moving: soyeht_protocol::PaneMove,
    pub events: Vec<(String, serde_json::Value)>,
    /// The request that caused the fence, whose result the commit records.
    pub user: Option<(&'a str, &'a str, &'a serde_json::Value)>,
    pub result: serde_json::Value,
}

/// How long a cancel that the agent has not answered waits before it is sent again.
const CANCEL_RESEND_MS: i64 = 1000;

/// The longest reason a stopped pane keeps, in bytes: it is shown to the person and recorded.
pub(super) const REASON_BYTES: usize = 512;

/// Why an agent process ended, from the exit status the supervisor recorded (`-1` when a signal
/// ended it, `None` when none was recorded).
pub(super) fn exit_reason(code: Option<i64>) -> String {
    match code.map(super::terminals::shown_exit_code) {
        None | Some(0) => "Agent process exited".into(),
        Some(-1) => "Agent process was stopped by the system".into(),
        Some(code) => format!("Agent process exited with code {code}"),
    }
}

impl Core {
    /// Settles the result of a step of an agent's poll. A process the supervisor no longer has
    /// is recovered; a failure of the pane alone stops the pane and spares the panes after it; a
    /// failure every pane shares (storage, the supervisor) is returned and stops the cycle.
    pub(crate) fn settle_agent_poll(&mut self, id: &str, polled: Result<()>) -> Result<()> {
        let Err(error) = polled else {
            return Ok(());
        };
        if errors::missing_supervisor_instance(&error) {
            // A respawn that fails leaves the pane without a process: it is retried or
            // stopped, not returned.
            let recovered = self.recover_missing_agent(id);
            self.spawn_begun(id, recovered);
            Ok(())
        } else if errors::agent_poll_failure_is_global(&error) {
            Err(error)
        } else {
            // Failure publication and process retirement are durable; an error there still
            // stops the cycle.
            self.fail_agent(id, &error.to_string())
        }
    }

    /// Processes of `pane` on the current supervisor not yet handed over to the retirement ledger.
    fn unclosed_agent_processes(
        &self,
        running: &super::Running,
        saved: &crate::model::StoredPane,
    ) -> Vec<RetiredAgentProcess> {
        let current = self.ptyd.as_ref().map(|p| p.supervisor_id());
        let mut processes = Vec::new();
        if saved.supervisor_id.as_deref() == current
            && let (Some(instance_id), Some(supervisor_id)) =
                (&saved.instance_id, &saved.supervisor_id)
            && !running.idle.already_closed(instance_id)
        {
            processes.push(RetiredAgentProcess {
                instance_key: saved.instance_key.clone(),
                instance_id: instance_id.clone(),
                supervisor_id: supervisor_id.clone(),
            });
        }
        processes.extend(
            running
                .state
                .terminals
                .values()
                .filter(|terminal| terminal.supervisor_id.as_deref() == current)
                .filter_map(Terminal::retirement)
                .filter(|process| !running.idle.already_closed(&process.instance_id)),
        );
        processes
    }

    /// Whether a stopped agent still owes a sign-in check or process hand-over.
    pub(super) fn faulted_agent_has_work(&self, pane: &str) -> bool {
        self.agents
            .get(pane)
            .zip(self.panes.get(pane))
            .is_some_and(|(agent, running)| {
                agent.state.login_pane_id.is_some()
                    || agent.state.unconfirmed_login_pane_id.is_some()
                    || !self
                        .unclosed_agent_processes(agent, &running.stored)
                        .is_empty()
            })
    }

    pub fn close_agent_processes(&mut self, pane: &str) -> Result<()> {
        let running = self.agents.require(pane)?;
        let saved = &errors::invariant(self.panes.get(pane), "Agent pane disappeared")?.stored;
        let processes = self.unclosed_agent_processes(running, saved);
        let handed: Vec<_> = processes
            .iter()
            .map(|process| process.instance_id.clone())
            .collect();
        self.retire_processes(pane, processes)?;
        for instance_id in handed {
            errors::invariant(self.agents.get_mut(pane), "Agent runtime disappeared")?
                .idle
                .mark_closed(instance_id);
        }
        Ok(())
    }

    pub fn fail_agent(&mut self, pane: &str, reason: &str) -> Result<()> {
        self.stop_agent(pane, reason, false)
    }

    /// Stops a pane whose harness has no mode within the ceiling of the agent that started it. The
    /// harness itself is fine, so what `harness.list` says of its setup does not change.
    pub(super) fn stop_agent_above_ceiling(&mut self, pane: &str, reason: &str) -> Result<()> {
        self.stop_agent(pane, reason, true)
    }

    fn stop_agent(&mut self, pane: &str, reason: &str, setup_unaffected: bool) -> Result<()> {
        self.stop_agent_for(pane, reason, setup_unaffected, None)
    }

    /// Stops the agent of a pane that a move fences (contract 26, section 8.1): the same stop as
    /// a failure, with the move's row, events and `Pane.move` in the commit, so the fence is
    /// durable before anything else reads the folder. No attention item is raised and no message
    /// is added to the transcript: nothing has failed, the session is leaving.
    pub(crate) fn fence_agent(&mut self, pane: &str, fence: Fence<'_>) -> Result<()> {
        let reason = fence.reason.clone();
        self.stop_agent_for(pane, &reason, true, Some(fence))
    }

    fn stop_agent_for(
        &mut self,
        pane: &str,
        reason: &str,
        setup_unaffected: bool,
        fence: Option<Fence<'_>>,
    ) -> Result<()> {
        let mut state = self.agent_state(pane)?;
        if state.phase == Phase::Faulted && fence.is_none() {
            return self.close_agent_processes(pane);
        }
        let task_owner_loss = if fence.is_none() {
            self.task_owner_loss(pane, "returned: the pane closed")?
        } else {
            None
        };
        let reason = soyeht_protocol::text::bounded(reason, REASON_BYTES);
        let mut saved = self.pane(pane)?.stored.clone();
        let mut changes = Changes {
            retire_instance: saved.instance_id.clone().zip(saved.supervisor_id.clone()),
            clear_replay: true,
            task_owner_loss,
            setup_unaffected,
            ..Changes::default()
        };
        let (user, result) = match fence {
            Some(fence) => {
                saved.pane.r#move = Some(fence.moving);
                changes.moves = Some(fence.row);
                changes.events = fence.events;
                (fence.user, fence.result)
            }
            None => (None, json!({})),
        };
        let fenced = changes.moves.is_some();
        if state.phase != Phase::Faulted {
            settle_what_is_open(self, pane, &mut state, &mut changes)?;
            if !fenced {
                changes.messages.push(transcript::new_message(
                    &mut state,
                    saved.pane.generation,
                    TranscriptRole::System,
                    TranscriptKind::System,
                    reason.into(),
                    true,
                )?);
            }
            fail_work_in_flight(&mut state, &mut changes, pane, reason, self.now_ms())?;
            if !fenced && state.loads_placed_session() {
                // The harness went away while it loaded the session a move placed: the next start
                // opens a new session from the package instead of loading the same one again, as
                // it does when the harness says the session is not there (contract 26, 6.2).
                super::responses::record_lost(
                    &self.store,
                    &self.timestamp(),
                    &mut state,
                    &saved,
                    &mut changes,
                    reason.into(),
                )?;
            }
            state.client = Default::default();
            state.cancel_at_ms = None;
            state.cancelled_for_ceiling = false;
            state.release_held_updates();
            state.phase = Phase::Faulted;
            clear_no_signal(pane, &saved.pane.state, &PaneState::Dead, &mut changes);
            saved.pane.state = PaneState::Dead;
            saved.pane.source = StateSource::Protocol;
            saved.pane.confidence = 1.0;
            saved.pane.phrase = reason.into();
            if !fenced {
                changes.attention.push(AttentionItem {
                    attention_id: format!("{pane}:stopped"),
                    pane_id: pane.into(),
                    request_id: None,
                    message: format!("Agent stopped: {reason}"),
                    created_at: self.timestamp(),
                });
            }
        }
        self.commit_agent(saved, state, changes, user, result)?;
        self.close_agent_processes(pane)
    }

    /// Whether the short wait `key`, which began at `stamp_ms`, has lasted `limit_ms`. From the
    /// moment it is first seen, which is the next tick, it is measured with the time the engine was awake, so that a sleep
    /// of the computer does not end it and a clock set back does not hold it.
    pub(super) fn wait_elapsed(
        &mut self,
        pane: &str,
        key: &'static str,
        stamp_ms: i64,
        limit_ms: i64,
    ) -> bool {
        let up = self.clock.uptime_ms();
        let already = self.now_ms().saturating_sub(stamp_ms).max(0);
        let Some(agent) = self.agents.get_mut(pane) else {
            return false;
        };
        let wait = agent.idle.waits.entry(key).or_insert((i64::MIN, 0));
        if wait.0 != stamp_ms {
            *wait = (stamp_ms, up.saturating_sub(already));
        }
        up.saturating_sub(wait.1) >= limit_ms
    }

    pub fn check_agent_deadlines(&mut self, pane: &str) -> Result<bool> {
        let mut state = self.agent_state(pane)?;
        let now = self.now_ms();
        if self.placed_session_overdue(pane, &state)? {
            return Ok(false);
        }
        if state.cancel_at_ms.is_some_and(|at| {
            self.wait_elapsed(pane, "cancel", at, limits::CANCEL_TIMEOUT_SEC as i64 * 1000)
        }) {
            self.fail_agent(pane, "Agent did not confirm cancellation within 10 seconds")?;
            return Ok(false);
        }
        if let Some(at) = state.cancel_at_ms
            && self.wait_elapsed(
                pane,
                "cancel_resend",
                state.cancel_sent_ms.unwrap_or(at),
                CANCEL_RESEND_MS,
            )
            && let Some(session) = state.session_id.clone()
        {
            // An agent that was still starting the turn when the cancel reached it drops the
            // cancel and runs the turn to its end. The notification is idempotent, so it is sent
            // again until the turn answers or the deadline above passes.
            if state.cancel_sent_ms == Some(at) {
                // Once a turn, so the log shows an adapter that dropped a cancel and not each resend.
                log::event("engine.agent_cancel_resent", &[("paneId", pane)]);
            }
            state.cancel_sent_ms = Some(now);
            let mut changes = Changes::default();
            changes.outgoing.push(soyeht_acp::client::cancel(&session));
            self.commit_agent_state(pane, &state, changes)?;
        }
        if let Some(operation) = state.operation.clone()
            && !state.operation_timed_out
            && let Some(sent_at_ms) = state
                .client
                .pending
                .values()
                .filter(|request| request.context == operation.operation_id)
                .map(|request| request.sent_at_ms as i64)
                .min()
            && self.wait_elapsed(
                pane,
                "config",
                sent_at_ms,
                limits::NO_SIGNAL_SEC as i64 * 1000,
            )
        {
            let reason = "Configuration confirmation timed out; the session remains open and the pending request is retained";
            state.operation_timed_out = true;
            let mut changes = Changes::default();
            changes.events.push(config_failed(
                pane,
                operation.config_id.clone(),
                operation.value.clone(),
                reason,
            )?);
            refuse_operation(&mut state, &mut changes, reason);
            self.commit_agent_state(pane, &state, changes)?;
        }
        self.warn_if_progress_is_unconfirmed(pane, state)?;
        Ok(true)
    }

    /// A session a move placed that the harness does not load in time is one it lost: the pane
    /// restarts its process to open a new session from the package (contract 26, section 6.2).
    /// Returns whether it did. During a harness switch the process stays: the switch may come
    /// back to it.
    fn placed_session_overdue(&mut self, pane: &str, state: &State) -> Result<bool> {
        if !state.loads_placed_session() || state.harness_switch.is_some() {
            return Ok(false);
        }
        let allowed = self.hooks.placed_session_load_ms() as i64;
        let load = state
            .client
            .pending
            .values()
            .find(|call| call.method == "session/load")
            .map(|call| call.sent_at_ms as i64);
        let Some(sent_at_ms) = load else {
            return Ok(false);
        };
        if !self.wait_elapsed(pane, "placed_load", sent_at_ms, allowed) {
            return Ok(false);
        }
        let mut state = state.clone();
        let saved = self.pane(pane)?.stored.clone();
        let mut changes = Changes::default();
        let timestamp = self.timestamp();
        super::responses::record_lost(
            &self.store,
            &timestamp,
            &mut state,
            &saved,
            &mut changes,
            "The harness did not load the session in time".into(),
        )?;
        // The process may still answer the load and replay the session: a new one takes its place.
        state.phase = Phase::RestartAfterProbe;
        self.commit_agent(saved, state, changes, None, json!({}))?;
        self.restart_after_probe(pane)?;
        Ok(true)
    }

    /// Stores `state` and `changes` for the pane as it is, with no user request behind them.
    fn commit_agent_state(&mut self, pane: &str, state: &State, changes: Changes) -> Result<()> {
        self.commit_agent(
            self.pane(pane)?.stored.clone(),
            state.clone(),
            changes,
            None,
            json!({}),
        )?;
        Ok(())
    }

    fn warn_if_progress_is_unconfirmed(
        &mut self,
        pane: &str,
        state: super::state::State,
    ) -> Result<()> {
        let is_no_signal = self.pane(pane)?.stored.pane.state == PaneState::NoSignal;
        let waiting_for_non_prompt_reply = state.active.is_none()
            && (state.operation.is_some()
                || matches!(
                    state.phase,
                    Phase::Initializing | Phase::Opening | Phase::Loading
                ));
        let last = state.last_update_ms.max(
            state
                .client
                .pending
                .values()
                .map(|c| c.sent_at_ms as i64)
                .min()
                .unwrap_or(0),
        );
        let silent_since = if state.active.is_some() && !state.active_output_observed {
            state.active_silent_since_ms
        } else if waiting_for_non_prompt_reply {
            Some(last)
        } else {
            None
        };
        if silent_since.is_none()
            && let Some(agent) = self.agents.get_mut(pane)
        {
            // The next silence is measured from its own start, even when a clock that was set
            // back gives it the same stamp.
            agent.idle.waits.remove("no_signal");
        }
        let human_question = self
            .store
            .agent_open_requests(pane)
            .map_err(errors::storage)?
            .iter()
            .any(|r| super::questions::asks_the_person(&r.method));
        // Parsed protocol state decides whether the turn has produced output.
        // Elapsed time only escalates a non-destructive presentation; it never
        // infers activity, cancels, restarts, or otherwise acts on the turn.
        if silent_since.is_some_and(|at| {
            self.wait_elapsed(pane, "no_signal", at, limits::NO_SIGNAL_SEC as i64 * 1000)
        }) && !human_question
            && !is_no_signal
        {
            let mut saved = self.pane(pane)?.stored.clone();
            saved.pane.state = PaneState::NoSignal;
            saved.pane.source = StateSource::Protocol;
            saved.pane.confidence = 0.0;
            let prompt_is_silent = state.active.is_some();
            saved.pane.phrase = if prompt_is_silent {
                format!(
                    "The agent has produced no output for {} seconds; the turn is still active",
                    limits::NO_SIGNAL_SEC
                )
            } else {
                format!(
                    "No protocol signal for {} seconds; process state is unconfirmed",
                    limits::NO_SIGNAL_SEC
                )
            };
            let changes = Changes {
                attention: vec![AttentionItem {
                    attention_id: format!("{pane}:no-signal"),
                    pane_id: pane.into(),
                    request_id: None,
                    message: if prompt_is_silent {
                        format!(
                            "The agent has produced no output for {} seconds. The current turn remains active.",
                            limits::NO_SIGNAL_SEC
                        )
                    } else {
                        format!(
                            "No protocol signal for {} seconds. The current operation remains active.",
                            limits::NO_SIGNAL_SEC
                        )
                    },
                    created_at: self.timestamp(),
                }],
                ..Changes::default()
            };
            self.commit_agent(saved, state, changes, None, json!({}))?;
        }
        Ok(())
    }
}

/// Drops the no-signal attention notice when a pane leaves `PaneState::NoSignal`.
pub(super) fn clear_no_signal(pane: &str, was: &PaneState, now: &PaneState, changes: &mut Changes) {
    if *was == PaneState::NoSignal && *now != PaneState::NoSignal {
        changes.remove_attention.push(format!("{pane}:no-signal"));
    }
}

/// The turn, the configuration change and the caller waiting on it end together, with `reason`,
/// when the process that held them is gone.
pub(super) fn fail_work_in_flight(
    state: &mut State,
    changes: &mut Changes,
    pane: &str,
    reason: &str,
    now_ms: i64,
) -> Result<()> {
    super::reset::end_active_turn(pane, state, changes, TurnStopReason::Error)?;
    super::carried::settle(pane, state, &TurnStopReason::Error, now_ms, changes)?;
    if let Some(operation) = state.operation.take() {
        changes.events.push(config_failed(
            pane,
            operation.config_id,
            operation.value,
            reason,
        )?);
    }
    refuse_operation(state, changes, reason);
    Ok(())
}

/// The questions and the messages still open when nobody is left to answer or to go on writing.
pub(super) fn settle_what_is_open(
    core: &Core,
    pane: &str,
    state: &mut State,
    changes: &mut Changes,
) -> Result<()> {
    let at = core.timestamp();
    super::questions::decide_open_as_system(&core.store, pane, state, changes, &at)?;
    changes.outgoing.clear();
    transcript::close(&core.store, pane, state, changes)
}

/// Tells whoever changed a setting that the harness will not confirm it.
pub(super) fn refuse_operation(state: &mut State, changes: &mut Changes, reason: &str) {
    if let Some(user) = state.operation_user.take() {
        changes.completed_user = Some(super::pending::Completion {
            user,
            result: Err(errors::wire(errors::harness_unavailable(reason))),
        });
    }
}

#[cfg(test)]
mod pane_failure_tests {
    use super::super::{
        Changes,
        state::{MovedSession, Phase},
        transcript,
    };
    use super::exit_reason;
    use crate::{errors, ports::StorePort, test_panes};
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    use serde_json::json;
    use soyeht_protocol::{ErrorKind, PaneState, TranscriptKind, TranscriptRole, limits};
    use soyeht_ptyd::wire::{Instance, ProcessKind, Request, Response, Spawn};
    use std::sync::{Arc, Mutex};

    /// A pane with no agent, and one that does not exist, fail with a typed error where the
    /// roster once indexed a map and panicked.
    #[test]
    fn an_agent_step_on_a_pane_with_no_agent_fails_with_an_error_and_changes_nothing() {
        let (mut core, directory) = test_panes::core_with_workspace("workspace");
        let shell = test_panes::insert_terminal_pane(&mut core, &directory, "shell", false);
        let before = core.panes[&shell].stored.clone();

        for pane in [shell.as_str(), "missing"] {
            assert!(core.fail_agent(pane, "Agent process exited").is_err());
            assert!(core.poll_agent(pane).is_err());
            assert!(core.poll_agent_terminals(pane).is_err());
            assert!(core.close_agent_processes(pane).is_err());
            assert!(core.agent_spawn_config(pane).is_err());
            assert!(!core.agent_may_rest(pane));
        }
        assert!(core.pane(&shell).is_ok());
        assert!(core.pane("missing").is_err());
        assert!(core.pane_spawn_config("missing").is_err());
        let error = core.agents.require(&shell).err();
        assert!(error.is_some_and(|error| errors::kind(&error) == ErrorKind::InternalError));
        assert!(!core.panes[&shell].stored.closed);
        assert_eq!(core.panes[&shell].stored.instance_id, before.instance_id);
        crate::test_paths::remove_after(core, directory);
    }

    /// A clock whose time of day and whose time awake part.
    struct Slept {
        now_ms: i64,
        uptime_ms: i64,
    }

    impl crate::ports::Clock for Slept {
        fn now_ms(&self) -> i64 {
            self.now_ms
        }

        fn uptime_ms(&self) -> i64 {
            self.uptime_ms
        }
    }

    #[test]
    fn a_short_wait_counts_neither_a_sleep_nor_a_step_of_the_clock() {
        let (mut core, directory) = test_panes::core_with_agent(&[]);
        let limit = limits::CANCEL_TIMEOUT_SEC as i64 * 1000;
        let mut at = |now_ms, uptime_ms| {
            core.clock = Arc::new(Slept { now_ms, uptime_ms });
            core.wait_elapsed("agent", "cancel", 1_000_000, limit)
        };
        assert!(!at(1_000_000, 50));
        assert!(!at(4_600_000, 150), "the computer slept for an hour");
        assert!(!at(500_000, 49 + limit), "the clock was set back");
        assert!(at(500_000, 50 + limit), "the wait still ends");
        crate::test_paths::remove_after(core, directory);
    }

    #[test]
    fn exit_reason_names_the_code_or_a_signal() {
        let windows_crash = i64::from(0xC000_0005_u32.cast_signed());
        for (code, expected) in [
            (None, "Agent process exited"),
            (Some(0), "Agent process exited"),
            (Some(1), "Agent process exited with code 1"),
            (Some(127), "Agent process exited with code 127"),
            (Some(-1), "Agent process was stopped by the system"),
            (
                Some(windows_crash),
                "Agent process exited with code 3221225477",
            ),
        ] {
            assert_eq!(exit_reason(code), expected, "{code:?}");
        }
    }

    #[test]
    fn a_pane_whose_agent_exited_with_a_code_reports_it_on_poll_and_adoption() {
        let (mut core, directory) = test_panes::core_with_agent(&[]);
        core.link_supervisor(Box::new(test_panes::Answering(test_panes::ended_process(
            "instance-0",
            "key",
            Some(127),
        ))));
        core.poll_agent("agent").unwrap();
        let shown = &core.pane("agent").unwrap().stored.pane;
        assert_eq!(shown.state, PaneState::Dead);
        assert_eq!(shown.phrase, "Agent process exited with code 127");
        let page = core.store.agent_transcript("agent", None, 10).unwrap();
        assert!(
            page.items
                .iter()
                .any(|item| item.text == "Agent process exited with code 127")
        );
        crate::test_paths::remove_after(core, directory);

        let (mut core, directory) = test_panes::core_with_agent(&[]);
        let mut spawn: Spawn = test_panes::pty_spawn("key");
        spawn.kind = ProcessKind::PipesAcp;
        core.adopt_agent(
            "agent",
            &Instance {
                instance_id: "instance-0".into(),
                supervisor_id: "answering".into(),
                spawn,
                pid: 7,
                closed: false,
                exit_code: Some(-1),
            },
        )
        .unwrap();
        let shown = &core.pane("agent").unwrap().stored.pane;
        assert_eq!(shown.state, PaneState::Dead);
        assert_eq!(shown.phrase, "Agent process was stopped by the system");
        crate::test_paths::remove_after(core, directory);
    }

    #[test]
    fn an_overdue_placed_session_restarts_its_process_and_ignores_a_late_answer() {
        let (mut core, directory) = test_panes::core_with_agent(&[]);
        let mut saved = core.pane("agent").unwrap().stored.clone();
        saved.supervisor_id = Some("answering".into());
        let mut state = core.agent_state("agent").unwrap();
        let mut changes = Changes::default();
        changes.messages.push(
            transcript::new_message(
                &mut state,
                saved.pane.generation,
                TranscriptRole::User,
                TranscriptKind::Message,
                "carry this message".into(),
                true,
            )
            .unwrap(),
        );
        state.phase = Phase::Loading;
        state.session_id = Some("moved-session".into());
        state.moved_session = Some(MovedSession {
            move_id: "move-1".into(),
            session_id: "moved-session".into(),
        });
        let request = state
            .client
            .request("session/load", json!({}), "load", 1_000_000)
            .unwrap();
        let soyeht_acp::Message::Request { id: load_id, .. } = request else {
            panic!("expected session/load request");
        };
        let late_reply = format!("{}\n", json!({"jsonrpc":"2.0","id":load_id,"result":{}}));
        core.commit_agent(saved, state, changes, None, json!({}))
            .unwrap();

        let closed = Arc::new(Mutex::new(Vec::new()));
        let seen_closed = Arc::clone(&closed);
        let spawns = Arc::new(Mutex::new(0usize));
        let count = Arc::clone(&spawns);
        core.link_supervisor(Box::new(test_panes::Answering(move |request| {
            Ok(match request {
                Request::Close { instance_id } => {
                    seen_closed.lock().unwrap().push(instance_id);
                    Response::Ok
                }
                Request::Spawn(config) => {
                    let mut n = count.lock().unwrap();
                    *n += 1;
                    Response::Instance(Instance {
                        instance_id: format!("instance-{n}"),
                        supervisor_id: "answering".into(),
                        spawn: config,
                        pid: 10 + *n as u32,
                        closed: false,
                        exit_code: None,
                    })
                }
                Request::Drain {
                    instance_id,
                    from_seq,
                } if instance_id == "instance-0" => {
                    test_panes::read_of(from_seq, late_reply.as_bytes())
                }
                Request::Drain { from_seq, .. } => test_panes::quiet_read(from_seq),
                Request::Input { bytes, .. } => Response::Accepted {
                    bytes: STANDARD.decode(bytes).unwrap().len(),
                },
                _ => Response::Ok,
            })
        })));

        let limit = core.hooks.placed_session_load_ms() as i64;
        core.clock = Arc::new(Slept {
            now_ms: 1_000_000,
            uptime_ms: 0,
        });
        assert!(core.check_agent_deadlines("agent").unwrap());
        core.clock = Arc::new(Slept {
            now_ms: 1_000_000,
            uptime_ms: limit,
        });
        let switch = crate::agents::switching::tests::checkpoint(false);
        core.agents.get_mut("agent").unwrap().state.harness_switch = Some(switch);
        core.check_agent_deadlines("agent").unwrap();
        assert!(closed.lock().unwrap().is_empty(), "a switch keeps it");
        core.agents.get_mut("agent").unwrap().state.harness_switch = None;
        assert!(!core.check_agent_deadlines("agent").unwrap());

        assert_eq!(*closed.lock().unwrap(), ["instance-0"]);
        let stored = &core.pane("agent").unwrap().stored;
        assert_eq!(stored.instance_id.as_deref(), Some("instance-1"));
        let state = core.agent_state("agent").unwrap();
        assert_eq!(state.phase, Phase::Initializing);
        assert!(state.session_id.is_none());
        assert_eq!(state.queue.len(), 1);
        core.poll_agent("agent").unwrap();
        assert_ne!(
            core.pane("agent").unwrap().stored.pane.state,
            PaneState::Dead
        );
        assert_eq!(
            core.agent_state("agent").unwrap().phase,
            Phase::Initializing
        );

        // The engine stopped between recording the loss and starting the new process: the late
        // answer of the old one is not read.
        let mut saved = core.pane("agent").unwrap().stored.clone();
        saved.instance_id = Some("instance-0".into());
        let mut state = core.agent_state("agent").unwrap();
        state.phase = Phase::RestartAfterProbe;
        core.commit_agent(saved, state, Changes::default(), None, json!({}))
            .unwrap();
        core.poll_agent("agent").unwrap();
        let stored = &core.pane("agent").unwrap().stored;
        assert_eq!(stored.instance_id.as_deref(), Some("instance-2"));
        assert_ne!(stored.pane.state, PaneState::Dead);
        crate::test_paths::remove_after(core, directory);
    }
}
