//! Atomic replacement of one live ACP harness with another.
//!
//! The original process and checkpoint remain authoritative while a candidate
//! initializes beside it. Only a candidate that has opened a native session,
//! accepted requested configuration, and accepted the bounded continuation
//! package may replace the pane's durable runtime. It has accepted the package
//! at the first sign that it took it (`acceptance`), not when it has answered it:
//! the answer is the first turn of the pane on its new agent.

use super::{
    Changes, adapter_directory,
    harness_sign_in::{self, SignInChange},
    naming, native_error,
    pending::{Completion, UserOperation},
    preparation::prepare_harness,
    registry::{self, PreparedHarness},
    state::{HarnessSwitchCheckpoint, InternalContinuation, Phase, RetiredAgentProcess, State},
    transcript, user_cli,
};
use crate::supervisor_handle::Supervisor;
use crate::{
    core::Core,
    dispatch::Outcome,
    errors::{self, Result},
};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use candidate::decode_candidate_output;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use soyeht_acp::{Message, config::Options, rpc::decode, session};
use soyeht_platform::log::{self, Failure as _};
use soyeht_protocol::{
    ConfigValue, PaneHarnessSwitchParams, PaneState, PromptItem, PromptOrigin, PromptStatus,
    StateSource, TranscriptKind, TranscriptRole, event, limits, method::PANE_HARNESS_SWITCH,
    ndjson::Decoder,
};
use soyeht_ptyd::wire::{Instance, ProcessKind, Request, Response, Spawn};
use stages::{Stage, Stages};
use std::{
    mem::discriminant,
    time::{Duration, Instant},
};
use uuid::Uuid;

mod acceptance;
mod candidate;
mod commit;
mod stages;
#[cfg(test)]
pub(crate) mod tests;

/// The `reason` of the queue events a switch publishes: the person's own choice holds the queue
/// while the new session starts, and the end of the switch gives it back.
const HARNESS_SWITCH_REASON: &str = "harness_switch";

/// The queue event a switch publishes: both events share one params type, so one place builds it.
fn queue_event(name: &str, pane: &str, paused: bool) -> (String, Value) {
    (
        name.into(),
        json!({"paneId":pane,"paused":paused,"reason":HARNESS_SWITCH_REASON}),
    )
}

/// What a switch tells the clients about the queue when it ends (done or failed), and the queue
/// it leaves in `state`. The switch paused the queue and told the clients, so it tells them again
/// unless the person's own interruption held it before the switch and still holds something. A
/// queue is never left paused with nothing in it, the engine's own package aside, once no switch is
/// in progress: nothing would say so, and the next message the person sends would wait for ever.
fn queue_released(
    pane: &str,
    checkpoint: &HarnessSwitchCheckpoint,
    state: &mut State,
) -> Vec<(String, Value)> {
    let held_by_the_person = checkpoint.previous_queue_paused && !state.only_packages_wait();
    state.queue_paused = held_by_the_person;
    (!held_by_the_person)
        .then(|| queue_event(event::PANE_QUEUE_RESUMED, pane, false))
        .into_iter()
        .collect()
}

/// How long a switch waits for the candidate to start and take the continuation package
/// (`harnessSwitchTimeoutSec`) before it is abandoned and the original session is restored. Until
/// then the pane is locked: it accepts no prompt, configuration change or close, and the switch
/// cannot be cancelled (ADR 0126). It says nothing of the turn that answers the package. The value
/// covers a harness that starts cold, which has taken 30 to 35 seconds. It is not the wait the
/// engine gives an open, which has no deadline and only turns to `no_signal` after `noSignalSec`.
const SWITCH_TIMEOUT: Duration = Duration::from_secs(limits::HARNESS_SWITCH_TIMEOUT_SEC as u64);

pub(crate) struct HarnessSwitchRuntime {
    params: PaneHarnessSwitchParams,
    launch: soyeht_protocol::HarnessLaunch,
    binary_digest: String,
    candidate: Option<Candidate>,
    deadline: Instant,
    stages: Stages,
}

struct Candidate {
    instance: Instance,
    saved: crate::model::StoredPane,
    state: State,
    decoder: Decoder,
    raw_output: Vec<u8>,
    /// Where the next record of its output starts, after the last one the switch took in: what
    /// follows is the pane's to read once the switch commits.
    consumed: u64,
    phase: CandidatePhase,
    /// The new harness's preferred mode, used when it does not offer the
    /// mode the pane kept from the previous harness.
    default_mode: Option<String>,
    /// The agent refused the sign-in remembered for its harness.
    sign_in_refused: bool,
    /// The request to write to its process in the next step, once.
    outgoing: Option<Message>,
}

impl HarnessSwitchRuntime {
    /// The process of the candidate, once it has been started.
    pub(crate) fn candidate_pid(&self) -> Option<u32> {
        self.candidate
            .as_ref()
            .map(|candidate| candidate.instance.pid)
    }

    /// The process of the candidate for the ledger that ends it, once it has been started.
    pub(super) fn candidate_process(&self) -> Option<RetiredAgentProcess> {
        let instance = &self.candidate.as_ref()?.instance;
        Some(RetiredAgentProcess {
            instance_key: instance.spawn.instance_key.clone(),
            instance_id: instance.instance_id.clone(),
            supervisor_id: instance.supervisor_id.clone(),
        })
    }
}

/// A candidate whose process has not been started yet.
struct Draft {
    saved: crate::model::StoredPane,
    state: State,
    default_mode: Option<String>,
    initialize: Message,
}

fn switch_params(raw: &Value) -> Result<PaneHarnessSwitchParams> {
    serde_json::from_value(raw.clone())
        .map_err(|_| errors::invalid("Invalid harness switch parameters"))
}

/// The job of the step of the switch of `pane`.
fn step_job(pane: &str) -> String {
    format!("switch:{pane}")
}

enum CandidatePhase {
    Initializing,
    /// Answering `authenticate` with the method the person chose for this harness.
    Authenticating,
    Opening,
    Configuring {
        option_id: String,
        desired: ConfigValue,
        remaining: Vec<(String, String)>,
    },
    /// Given the continuation package, which it has not taken yet.
    Continuing(FirstTurn),
}

/// The turn that answers the continuation package: the first of the pane on its new agent.
#[derive(Clone)]
struct FirstTurn {
    prompt: PromptItem,
    /// The queued prompts the package took in.
    carried: Vec<String>,
    sent_at_ms: i64,
}

impl Core {
    /// `pane.harness.switch`: reads the program of the new harness off the lock, then starts the
    /// switch, which answers the request when it ends.
    pub(crate) fn pane_switch(
        &self,
        connection: &str,
        request_id: Value,
        raw: &Value,
    ) -> Result<Outcome> {
        let params = switch_params(raw)?;
        self.switchable(&params)?;
        Ok(prepare_harness(
            self,
            connection,
            PANE_HARNESS_SWITCH,
            raw,
            move |directory| registry::prepare(directory, &params.harness),
            move |core, connection, raw, prepared| {
                let result = core.agent_harness_switch(connection, raw, prepared)?;
                core.native_rpc_result(connection, request_id, PANE_HARNESS_SWITCH, raw, result)
            },
        ))
    }

    /// The state of the pane `params` switches, when it can be switched now.
    fn switchable(&self, params: &PaneHarnessSwitchParams) -> Result<State> {
        let pane = params.pane_id.as_str();
        let state = self.agent_state(pane)?;
        crate::moves::refuse_busy(&self.pane(pane)?.stored.pane)?;
        if state.login_pane_id.is_some() {
            // Its terminal is the pane's: the person finishes the sign-in or cancels it first.
            return Err(errors::pane_busy("Sign-in is still pending"));
        }
        if self.agents.switch(pane).is_some()
            || state.harness_switch.is_some()
            // A step of a switch given up still ends, and would take a new one for its own.
            || self.background.is_active(&step_job(pane))
            || !state.retired_processes.is_empty()
            || state.operation.is_some()
            || matches!(
                state.phase,
                Phase::NeedsLogin | Phase::Faulted | Phase::Recovering
            )
        {
            return Err(errors::pane_busy("Another agent operation is pending"));
        }
        if state.launch.id == params.harness {
            return Err(errors::invalid("Choose a different harness"));
        }
        Ok(state)
    }

    /// Starts the switch `raw` asks for, to the harness whose program was read.
    pub fn agent_harness_switch(
        &mut self,
        connection: &str,
        raw: &Value,
        prepared: PreparedHarness,
    ) -> Result<Value> {
        let params = switch_params(raw)?;
        if let Some(result) = self.repeated_mutation(connection, PANE_HARNESS_SWITCH, raw)? {
            return Ok(result);
        }
        let pane = params.pane_id.as_str();
        let mut state = self.switchable(&params)?;
        let (launch, binary_digest) = prepared.of(&params.harness)?;
        // A package nobody acknowledged is refused before the pane is locked for the switch.
        let acknowledging =
            self.acknowledgement_of(connection, params.acknowledged_package.as_deref(), &launch)?;
        super::adapter_consent::require(&self.store, &launch, acknowledging.as_deref())?;
        let checkpoint = HarnessSwitchCheckpoint {
            user: UserOperation {
                scope: self.clients[connection].scope.clone(),
                key: params.idempotency_key.clone(),
            },
            from_harness: state.launch.id.clone(),
            to_harness: launch.id.clone(),
            to_name: launch.name.clone(),
            candidate_instance_key: Uuid::new_v4().to_string(),
            previous_queue_paused: state.queue_paused,
            model: params.model.clone(),
            effort: params.effort.clone(),
        };
        state.harness_switch = Some(checkpoint.clone());
        let mut saved = self.pane(pane)?.stored.clone();
        let mut changes = Changes {
            acknowledged_package: acknowledging,
            ..Changes::default()
        };
        if !state.queue_paused {
            state.queue_paused = true;
            changes
                .events
                .push(queue_event(event::PANE_QUEUE_PAUSED, pane, true));
        }
        if state.active.is_some() {
            super::methods::cancel(
                &self.store,
                pane,
                &mut state,
                &mut saved,
                &mut changes,
                self.now_ms(),
                &self.timestamp(),
            )?;
        }
        saved.pane.state = PaneState::Starting;
        saved.pane.phrase = format!("Switching to {}", launch.name);
        changes.events.push((
            event::PANE_HARNESS_SWITCH_STARTED.into(),
            json!({"paneId":pane,"fromHarness":checkpoint.from_harness,
                "toHarness":checkpoint.to_harness}),
        ));
        let pending = json!({"_nativePending":checkpoint.candidate_instance_key});
        let result = self
            .commit_agent(
                saved,
                state,
                changes,
                Some((connection, PANE_HARNESS_SWITCH, raw)),
                pending,
            )?
            .result;
        let now = Instant::now();
        super::adapter_install::forget_failure(&self.directory, &launch);
        self.agents.set_switch(
            pane.into(),
            HarnessSwitchRuntime {
                params,
                launch,
                binary_digest,
                candidate: None,
                deadline: now + SWITCH_TIMEOUT,
                stages: Stages::start(now),
            },
        );
        Ok(result)
    }

    /// The tick's part for the switches: starts the next step of each, which waits for the
    /// supervisor off the Core lock (ADR 0126) and is applied by a later tick. A switch whose step
    /// is on its way waits for it. A step that fails ends the switch and restores the original.
    pub(crate) fn advance_harness_switches(&mut self) -> Result<()> {
        let panes = self.agents.switch_panes();
        for pane in panes {
            if !self.background.accepts(&step_job(&pane)) {
                continue;
            }
            if let Err(error) = self.begin_switch_step(&pane) {
                self.fail_switch(&pane, error)?;
            }
        }
        Ok(())
    }

    fn begin_switch_step(&mut self, pane: &str) -> Result<()> {
        let runtime = errors::invariant(
            self.agents.switch(pane),
            "Harness switch runtime disappeared",
        )?;
        let candidate = runtime.candidate.as_ref();
        // Past the deadline nothing more is asked of the candidate, but what it said until then is
        // read once: it may have taken the package (`finish_candidate_read`).
        if self.switch_is_late(runtime) && candidate.is_none_or(|c| c.outgoing.is_some()) {
            return Err(not_ready_in_time());
        }
        if candidate.is_some() {
            return self.begin_candidate_read(pane);
        }
        if self.agent_state(pane)?.active.is_some() {
            return Ok(());
        }
        let (launch, digest) = (runtime.launch.clone(), runtime.binary_digest.clone());
        let (draft, spawn) = self.draft_switch_candidate(pane, &launch, &digest)?;
        self.begin_candidate_spawn(pane, draft, spawn)
    }

    /// Starts the candidate's process and writes its `initialize`, off the lock.
    fn begin_candidate_spawn(&mut self, pane: &str, draft: Draft, spawn: Spawn) -> Result<()> {
        // The candidate does not go through `Core::launch`, so it is checked here (ADR 0143).
        super::adapter_consent::require_spawn(&self.store, &spawn.argv)?;
        let supervisor = self.supervisor()?;
        let used = supervisor.clone();
        let directory = adapter_directory::to_prepare(&self.directory, &spawn.cwd);
        let profile = self.directory.clone();
        let (owner, initialize) = (pane.to_owned(), draft.initialize.clone());
        if super::adapter_install::is_locked_launch(&spawn.argv) {
            // The candidate may install its adapter first: not on a shared worker.
            self.background.run_alone(&step_job(pane));
        }
        self.spawn_prompt_background(
            step_job(pane),
            move || {
                if let Some(directory) = &directory {
                    adapter_directory::prepare(directory);
                }
                // The candidate is an adapter like a pane's: it drives the person's own CLI too.
                let given = user_cli::prepare(spawn, &profile)?;
                let Response::Instance(instance) = given.send(&supervisor)? else {
                    return Err(errors::ptyd_unavailable("Invalid candidate spawn response"));
                };
                let (keys, written) =
                    candidate::write_candidate(&supervisor, &instance.instance_id, &initialize);
                Ok((instance, keys, written))
            },
            move |core, started| {
                let result = core.finish_candidate_spawn(&owner, &used, draft, started);
                core.switch_step_ended(&owner, result)
            },
            |_| true,
        )
    }

    fn finish_candidate_spawn(
        &mut self,
        pane: &str,
        used: &Supervisor,
        draft: Draft,
        started: Result<(Instance, Vec<String>, Result<()>)>,
    ) -> Result<()> {
        let Some((instance, keys, written)) = self.settle_if_current(used, started)? else {
            return Ok(());
        };
        let Draft {
            saved,
            state,
            default_mode,
            ..
        } = draft;
        let candidate = Candidate {
            instance,
            saved,
            state,
            decoder: Decoder::new(0),
            raw_output: Vec::new(),
            consumed: 0,
            phase: CandidatePhase::Initializing,
            default_mode,
            sign_in_refused: false,
            outgoing: None,
        };
        // The candidate is recorded first: a failure from here on retires its process.
        let Some(runtime) = self.agents.switch_mut(pane) else {
            // The pane or workspace closed while the candidate was starting: end it now.
            self.confirm_candidate_writes(keys);
            self.close_process(&candidate.instance.instance_id);
            return self.settle_supervisor(used, written);
        };
        runtime.candidate = Some(candidate);
        runtime.stages.reached(Stage::CandidateStarted);
        self.confirm_candidate_writes(keys);
        self.settle_supervisor(used, written)
    }

    /// Writes what the last step queued and reads the candidate's output, off the lock.
    fn begin_candidate_read(&mut self, pane: &str) -> Result<()> {
        let supervisor = self.supervisor()?;
        let used = supervisor.clone();
        let candidate = errors::invariant(
            self.agents
                .switch(pane)
                .and_then(|runtime| runtime.candidate.as_ref()),
            "Harness switch candidate disappeared",
        )?;
        let (instance_id, from) = (
            candidate.instance.instance_id.clone(),
            candidate.decoder.next_offset(),
        );
        let outgoing = candidate.outgoing.clone();
        let owner = pane.to_owned();
        self.spawn_prompt_background(
            step_job(pane),
            move || {
                let (keys, written) = match &outgoing {
                    Some(message) => candidate::write_candidate(&supervisor, &instance_id, message),
                    None => (Vec::new(), Ok(())),
                };
                let output = written
                    .and_then(|()| candidate::read_candidate(&supervisor, &instance_id, from));
                Ok((keys, output))
            },
            move |core, read| {
                let result = core.finish_candidate_read(&owner, &used, read);
                core.switch_step_ended(&owner, result)
            },
            |_| true,
        )
    }

    /// Takes what the candidate said under the lock: decodes it and takes the next step of the
    /// handshake, or commits the switch. The deadline counts only once that has been looked at, so
    /// a candidate that took the package in time is not given up for being read late.
    fn finish_candidate_read(
        &mut self,
        pane: &str,
        used: &Supervisor,
        read: Result<(Vec<String>, Result<soyeht_ptyd::wire::Output>)>,
    ) -> Result<()> {
        // A write that was started and then failed or timed out is not repeated: its pages may
        // have reached the candidate, so the switch ends instead.
        let (keys, output) = self.settle_supervisor(used, read)?;
        self.confirm_candidate_writes(keys);
        let output = self.settle_supervisor(used, output)?;
        let Some(mut runtime) = self.agents.take_switch(pane) else {
            return Ok(());
        };
        let next_name = runtime.launch.name.clone();
        let params = runtime.params.clone();
        let advanced = match runtime.candidate.as_mut() {
            Some(candidate) => {
                let wrote = candidate.outgoing.take().is_some();
                if wrote && matches!(candidate.phase, CandidatePhase::Continuing(_)) {
                    runtime.stages.reached(Stage::PackageSent);
                }
                let (waited_in, answered) =
                    (discriminant(&candidate.phase), candidate.phase.answered());
                let advanced = decode_candidate_output(candidate, output).and_then(|records| {
                    self.apply_candidate_records(pane, &next_name, &params, candidate, records)
                });
                let committed = matches!(advanced, Ok(true));
                if (committed || waited_in != discriminant(&candidate.phase))
                    && let Some(stage) = answered
                {
                    runtime.stages.reached(stage);
                }
                if committed {
                    runtime.stages.reached(Stage::Accepted);
                }
                advanced
            }
            None => Err(errors::internal("Harness switch candidate disappeared")),
        };
        match advanced {
            Ok(true) => Ok(()),
            Ok(false) if self.switch_is_late(&runtime) => {
                self.agents.set_switch(pane.into(), runtime);
                Err(not_ready_in_time())
            }
            Ok(false) => {
                self.agents.set_switch(pane.into(), runtime);
                Ok(())
            }
            Err(error) => {
                self.agents.set_switch(pane.into(), runtime);
                Err(error)
            }
        }
    }

    fn switch_is_late(&self, runtime: &HarnessSwitchRuntime) -> bool {
        Instant::now() >= runtime.deadline || self.hooks.switch_time_is_over()
    }

    /// Ends the step of a switch: a step that failed ends the switch.
    fn switch_step_ended(&mut self, pane: &str, result: Result<()>) -> Result<()> {
        match result {
            Ok(()) => Ok(()),
            Err(error) => self.fail_switch(pane, error),
        }
    }

    /// Confirms the receipts of the writes to the candidate. Nobody waits for it: an unconfirmed
    /// receipt is reconciled when the supervisor returns.
    fn confirm_candidate_writes(&mut self, keys: Vec<String>) {
        for operation_key in keys {
            self.send_later(Request::ConfirmInput { operation_key });
        }
    }

    /// Ends the switch of `pane` because a step failed: its candidate is retired and the original
    /// session is restored.
    fn fail_switch(&mut self, pane: &str, error: errors::Error) -> Result<()> {
        let Some(mut runtime) = self.agents.take_switch(pane) else {
            return Ok(());
        };
        runtime.stages.failed(&error);
        let mut forget = None;
        if let Some(candidate) = runtime.candidate.take() {
            self.retire_failed_candidate(pane, &candidate.instance)?;
            if candidate.sign_in_refused {
                forget = Some(SignInChange::forget(&candidate.state.launch.id));
            }
        }
        let reason =
            soyeht_protocol::text::bounded(&error.to_string(), super::failures::REASON_BYTES)
                .to_owned();
        self.restore_failed_switch(pane, &reason, forget)
    }

    pub(crate) fn recover_harness_switches(&mut self, instances: &[Instance]) -> Result<()> {
        let panes = self.agents.panes();
        for pane in panes {
            // Closing an agent is forbidden while a switch is pending, so a
            // closed pane has no switch to recover. Keep it out of the
            // live-pane accessor so one historical pane cannot abort startup
            // reconciliation for every live process.
            if self.panes.get(&pane).is_some_and(|pane| pane.stored.closed) {
                continue;
            }
            let state = self.agent_state(&pane)?;
            let Some(checkpoint) = state.harness_switch.clone() else {
                continue;
            };
            self.agents.take_switch(&pane);
            if let Some(candidate) = instances
                .iter()
                .find(|instance| {
                    instance.spawn.instance_key == checkpoint.candidate_instance_key
                        && !instance.closed
                })
                .cloned()
            {
                self.retire_failed_candidate(&pane, &candidate)?;
            }
            self.restore_failed_switch(
                &pane,
                "Engine restarted before the new harness committed",
                None,
            )?;
        }
        Ok(())
    }

    /// Closes the processes the agents retired and forgets them once closed. The closes wait for
    /// the supervisor off the Core lock, one job per agent (ADR 0119); a close that fails leaves
    /// the process in the ledger for the next tick.
    pub(crate) fn cleanup_retired_agent_processes(&mut self) -> Result<()> {
        let panes = self.agents.panes_with_retired_processes();
        for pane in panes {
            let job = format!("retired:{pane}");
            let now = self.now_ms();
            // Not while the job runs, nor within the delay a refusal left.
            if !self.background.accepts(&job)
                || self
                    .agents
                    .get(&pane)
                    .is_none_or(|agent| !agent.idle.retired_close_due(now))
            {
                continue;
            }
            // Closed agent panes remain in the runtime map so their durable
            // process-retirement ledger can converge. `agent_state` rejects
            // closed panes by design, so cleanup must read this internal
            // state directly instead of turning one closed pane into a
            // poll-loop error that starves every pane after it.
            let Some(retired) = self
                .agents
                .get(&pane)
                .map(|agent| agent.state.retired_processes.clone())
            else {
                continue;
            };
            let current_supervisor = self
                .ptyd
                .as_ref()
                .map(|value| value.supervisor_id().to_owned());
            let (current, stale): (Vec<_>, Vec<_>) = retired
                .into_iter()
                .partition(|retired| current_supervisor.as_deref() == Some(&retired.supervisor_id));
            // A process of another supervisor is gone with it.
            let stale: Vec<String> = stale
                .into_iter()
                .map(|retired| retired.instance_id)
                .collect();
            if !stale.is_empty() {
                self.forget_retired(&pane, &stale)?;
            }
            let closing: Vec<String> = current
                .into_iter()
                .filter(|_| !self.hooks.fail_old_close())
                .map(|retired| retired.instance_id)
                .collect();
            if closing.is_empty() {
                continue;
            }
            let supervisor = self.supervisor()?;
            let used = supervisor.clone();
            let turn = self.turn(&closing.iter().map(String::as_str).collect::<Vec<_>>());
            self.spawn_background(
                job,
                move || {
                    turn.wait();
                    let mut closed = Vec::new();
                    let mut refused = Ok(());
                    for instance_id in closing {
                        match supervisor.call(Request::Close {
                            instance_id: instance_id.clone(),
                        }) {
                            Ok(_) => closed.push(instance_id),
                            Err(error) if errors::supervisor_link_lost(&error) => {
                                return Err(error);
                            }
                            // The process stays in the ledger; a later tick closes it again.
                            Err(error) => refused = refused.and(Err(error)),
                        }
                    }
                    Ok((closed, refused))
                },
                move |core, closed| {
                    let (closed, refused) = core.settle_supervisor(&used, closed)?;
                    core.note_retired_closes(&pane, refused);
                    core.forget_retired(&pane, &closed)
                },
            )?;
        }
        Ok(())
    }

    /// Settles what the supervisor said to the closes of `pane`'s retired processes: a refusal
    /// delays the next try, and is logged once per change of kind.
    fn note_retired_closes(&mut self, pane: &str, refused: Result<()>) {
        let now = self.now_ms();
        let Some(agent) = self.agents.get_mut(pane) else {
            return;
        };
        match refused {
            Ok(()) => agent.idle.retired_close_done(),
            Err(error) => {
                if agent.idle.retired_close_refused(now, &error.failure_kind()) {
                    log::failure(CLOSE_REFUSED, &error);
                }
            }
        }
    }

    /// Puts `processes` in the retirement ledger of `pane`, unless they are in it already.
    pub(crate) fn retire_processes(
        &mut self,
        pane: &str,
        processes: Vec<RetiredAgentProcess>,
    ) -> Result<()> {
        self.change_ledger(pane, |ledger| {
            for process in processes {
                if ledger
                    .iter()
                    .all(|retired| retired.instance_id != process.instance_id)
                {
                    ledger.push(process);
                }
            }
        })
    }

    /// Takes the processes `instance_ids` out of the retirement ledger of `pane`.
    fn forget_retired(&mut self, pane: &str, instance_ids: &[String]) -> Result<()> {
        self.change_ledger(pane, |ledger| {
            ledger.retain(|retired| !instance_ids.contains(&retired.instance_id));
        })
    }

    /// Applies `change` to the retirement ledger of `pane` and commits it if it grew or shrank.
    fn change_ledger(
        &mut self,
        pane: &str,
        change: impl FnOnce(&mut Vec<RetiredAgentProcess>),
    ) -> Result<()> {
        let Some(mut state) = self.agents.get(pane).map(|agent| agent.state.clone()) else {
            return Ok(());
        };
        let before = state.retired_processes.len();
        change(&mut state.retired_processes);
        if state.retired_processes.len() == before {
            return Ok(());
        }
        let saved = self.pane(pane)?.stored.clone();
        self.commit_agent(saved, state, Changes::default(), None, json!({}))
            .map(drop)
    }
}

/// The log event of a close of a retired process that the supervisor refused.
const CLOSE_REFUSED: &str = "engine.retired_close_failed";

/// Model and effort the switch asked for, then the mode the pane keeps when
/// the new harness offers it.
fn requested_options(params: &PaneHarnessSwitchParams, state: &State) -> Vec<(String, String)> {
    [
        ("model", params.model.as_ref()),
        ("effort", params.effort.as_ref()),
        (
            super::configuration::MODE_KEY,
            state
                .requested_options
                .get(super::configuration::MODE_KEY)
                .and_then(|value| match value {
                    ConfigValue::V0(mode) => Some(mode),
                    ConfigValue::V1(_) => None,
                }),
        ),
    ]
    .into_iter()
    .filter_map(|(name, value)| value.map(|value| (name.into(), value.clone())))
    .collect()
}

fn not_ready_in_time() -> errors::Error {
    errors::harness_unavailable("The selected harness did not become ready in time")
}

fn candidate_rpc_error(error: soyeht_acp::RpcError) -> errors::Error {
    if soyeht_acp::rpc::is_auth_required(&error) {
        errors::harness_unavailable("The selected harness requires sign-in")
    } else {
        errors::adapter_failure(&error)
    }
}
