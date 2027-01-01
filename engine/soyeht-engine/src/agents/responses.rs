use super::{
    Changes,
    handover::{self, Carried},
    harness_sign_in::{self, SignInChange},
    native_error, prompt_errors,
    purpose::{ProbeStep, Purpose},
    sign_in::needs_login,
    state::{Phase, State},
    transcript,
};
use crate::model::{config_failed, pending, turn_ended};
use crate::{
    errors::{self, Result},
    model::StoredPane,
    ports::StorePort,
    tasks::ports::TaskStorePort,
};
use serde_json::{Value, json};
use soyeht_acp::{
    Message, client,
    config::Options,
    session::{self, Initialization},
};
use soyeht_protocol::{PaneConfigChangedDraft, PaneSessionStartedDraft};
use soyeht_protocol::{PaneState, TranscriptKind, TranscriptRole, TurnStopReason, event};
use std::path::Path;

mod probe;
use probe::{probe_new_response, probe_response};

pub const PROBED_METHODS: [&str; 3] = ["session/list", "session/load", "session/set_config_option"];

pub struct Runtime<'runtime> {
    pub data_directory: &'runtime Path,
    pub now_ms: i64,
    pub timestamp: &'runtime str,
}

pub fn call(
    state: &mut State,
    changes: &mut Changes,
    method: &str,
    params: Value,
    purpose: &Purpose,
    now_ms: i64,
) -> Result<()> {
    if method == "session/prompt" {
        state.active_output_observed = false;
        state.active_silent_since_ms = Some(now_ms);
    }
    changes.outgoing.push(
        state
            .client
            .request(method, params, &purpose.context(), now_ms as u64)
            .map_err(native_error)?,
    );
    Ok(())
}

pub(crate) fn open(
    store: &(impl StorePort + TaskStorePort),
    runtime: &Runtime<'_>,
    state: &mut State,
    saved: &StoredPane,
    changes: &mut Changes,
) -> Result<()> {
    let servers = if state.mcp_enabled {
        vec![super::mcp::declaration(
            store,
            runtime.data_directory,
            state,
            saved,
        )?]
    } else {
        Vec::new()
    };
    // A new harness process cannot report the previous one's subagents.
    super::subagents::disconnect_all(store, &saved.pane.pane_id, state, changes)?;
    let persona = super::persona::text(store, state, &saved.pane.workspace_id)?;
    if let Some(id) = state.session_id.clone() {
        state.phase = Phase::Loading;
        changes.clear_replay = true;
        state.replay_role = None;
        state.replay_user = None;
        state.persona_replay = None;
        state.forget_open_messages();
        // A switched session starts at the switch, so its marker leads the
        // replay. The replayed continuation prompt itself is suppressed.
        if state.internal_continuation.is_some() {
            changes.replay_messages = true;
            let marker = transcript::handover(state, saved.pane.generation)?;
            changes.messages.push(marker);
        }
        call(
            state,
            changes,
            "session/load",
            super::opening::parameters(
                runtime.data_directory,
                state,
                persona.as_deref(),
                client::load_session_with_mcp(&saved.pane.cwd, &id, &servers),
            )?,
            &Purpose::Load,
            runtime.now_ms,
        )
    } else {
        // A hook capability belongs to one native session. Rotating before
        // session/new makes the prior session's command unusable immediately,
        // including the recovery path after session/load reports it missing.
        state.rotate_hook_binding()?;
        state.release_held_updates();
        state.phase = Phase::Opening;
        call(
            state,
            changes,
            "session/new",
            super::opening::parameters(
                runtime.data_directory,
                state,
                persona.as_deref(),
                client::new_session_with_mcp(&saved.pane.cwd, &servers),
            )?,
            &Purpose::Open,
            runtime.now_ms,
        )
    }
}

pub(super) fn finish_configuration(
    state: &mut State,
    saved: &StoredPane,
    method: &str,
    operation: soyeht_protocol::ConfigOperation,
    native_result: std::result::Result<Value, soyeht_acp::RpcError>,
    changes: &mut Changes,
) -> Result<()> {
    let confirmation = native_result
        .map_err(|error| {
            if error.code == -32602 {
                errors::invalid(errors::adapter_cause(&error))
            } else {
                errors::adapter_failure(&error)
            }
        })
        .and_then(|value| {
            state
                .options
                .confirmed(Some(method), &operation.config_id, &operation.value, &value)
                .map_err(native_error)
        });
    let result = match confirmation {
        Ok(options) => {
            let initial = state.initial_option.take();
            if let Some(key) = &initial {
                state.requested_options.remove(key);
            }
            let config = options.asked(Some(method), &operation.config_id).to_owned();
            super::configuration::confirmed(state, options, &config);
            // A mode held to its ceiling says nothing of the option that failed before it.
            if initial.as_deref() != Some(super::configuration::MODE_KEY) {
                state.initial_config_failed = false;
            }
            changes.events.push(pending(&PaneConfigChangedDraft {
                pane_id: saved.pane.pane_id.clone(),
                config_id: operation.config_id.clone(),
                value: operation.value.clone(),
                options: state.options.values.clone(),
                session_preserved: true,
            })?);
            Ok(super::configuration::applied(&operation.value))
        }
        Err(error) => {
            match state.initial_option.take() {
                Some(key) if key == super::configuration::MODE_KEY => {
                    super::configuration::refused_mode(
                        state,
                        saved.pane.generation,
                        &operation.value,
                        changes,
                    )?;
                }
                Some(_) => state.initial_config_failed = true,
                None => {}
            }
            changes.events.push(config_failed(
                &saved.pane.pane_id,
                operation.config_id.clone(),
                operation.value.clone(),
                &error.to_string(),
            )?);
            Err(error)
        }
    };
    if let Some(user) = state.operation_user.take() {
        changes.completed_user = Some(super::pending::Completion {
            user,
            result: result.map_err(errors::wire),
        });
    }
    state.operation = None;
    Ok(())
}

fn initialized_version(state: &State) -> Result<&str> {
    Ok(&errors::invariant(
        state.initialized.as_ref(),
        "Agent session opened before initialization completed",
    )?
    .version)
}

fn fingerprint(state: &State, version: &str) -> Result<String> {
    session::fingerprint(&state.binary_digest, version, &json!(state.launch)).map_err(native_error)
}

type NativeResult = std::result::Result<Value, soyeht_acp::RpcError>;

fn auth_response(
    state: &mut State,
    saved: &StoredPane,
    changes: &mut Changes,
    result: NativeResult,
) -> Result<()> {
    let ok = result.is_ok();
    state.auth_required = !ok;
    if !ok {
        changes.sign_in = Some(SignInChange::forget(&state.launch.id));
    }
    state.phase = if ok {
        Phase::RestartAfterProbe
    } else {
        Phase::NeedsLogin
    };
    state.probe_started_ms = None;
    changes.clear_failed_probes = ok;
    let reason = result
        .err()
        .map(|error| error.cause())
        .unwrap_or_else(|| "Sign-in completed".into());
    changes.events.push(super::authentication::auth_finished(
        &saved.pane.pane_id,
        ok,
        &reason,
    )?);
    Ok(())
}

fn initialize_response(
    store: &(impl StorePort + TaskStorePort),
    runtime: &Runtime<'_>,
    state: &mut State,
    saved: &StoredPane,
    changes: &mut Changes,
    result: NativeResult,
) -> Result<()> {
    let value = result.map_err(|error| errors::adapter_failure(&error))?;
    let info = Initialization::parse(&value).map_err(native_error)?;
    state.fingerprint = fingerprint(state, &info.version)?;
    // A process that has not authenticated yet cannot open the session the person's
    // sign-in was for, so it is signed in with the method the person chose for this harness
    // before the probe or the session.
    let method = harness_sign_in::method_to_send(store, &state.launch.id, &info)?;
    state.initialized = Some(info);
    if let Some(method) = method {
        return call(
            state,
            changes,
            "authenticate",
            json!({"methodId":method}),
            &Purpose::Reauthenticate,
            runtime.now_ms,
        );
    }
    after_initialize(state, changes, saved, (store, runtime))
}

fn reauthentication_response(
    store: &(impl StorePort + TaskStorePort),
    runtime: &Runtime<'_>,
    state: &mut State,
    saved: &mut StoredPane,
    changes: &mut Changes,
    result: NativeResult,
) -> Result<()> {
    if result.is_ok() {
        return after_initialize(state, changes, saved, (store, runtime));
    }
    refuse_reauthentication(state, saved, changes)
}

/// The agent no longer accepts that sign-in: the person signs in again.
fn refuse_reauthentication(
    state: &mut State,
    saved: &mut StoredPane,
    changes: &mut Changes,
) -> Result<()> {
    changes.sign_in = Some(SignInChange::forget(&state.launch.id));
    needs_login(state, saved, changes)
}

/// The probe of an agent version nobody has probed yet, or else the pane's session.
fn after_initialize(
    state: &mut State,
    changes: &mut Changes,
    saved: &StoredPane,
    (store, runtime): (&(impl StorePort + TaskStorePort), &Runtime<'_>),
) -> Result<()> {
    let mut all_known = true;
    for method in PROBED_METHODS {
        all_known &= store
            .agent_probe(&state.fingerprint, method)
            .map_err(errors::storage)?
            .is_some();
    }
    if all_known {
        return open(store, runtime, state, saved, changes);
    }
    state.phase = Phase::ProbeNew;
    state.probe_started_ms = Some(runtime.now_ms);
    call(
        state,
        changes,
        "session/new",
        client::new_session(&saved.pane.cwd),
        &Purpose::Probe(ProbeStep::New),
        runtime.now_ms,
    )
}

pub(crate) fn session_response(
    store: &(impl StorePort + TaskStorePort),
    runtime: &Runtime<'_>,
    state: &mut State,
    saved: &mut StoredPane,
    purpose: &Purpose,
    changes: &mut Changes,
    result: NativeResult,
) -> Result<()> {
    if result.is_err() {
        state.release_held_updates();
    }
    match result {
        Ok(value) => {
            session_opened(store, state, saved, purpose, changes, &value)?;
            if *purpose == Purpose::Open {
                super::held_updates::apply_held(
                    store,
                    &saved.pane.pane_id,
                    saved.pane.generation,
                    state,
                    runtime.timestamp,
                    changes,
                )?;
            }
            Ok(())
        }
        Err(error) if soyeht_acp::rpc::is_auth_required(&error) => {
            needs_login(state, saved, changes)
        }
        // A session a move placed that the harness cannot load, whatever the reason it gives, is
        // one the harness lost: the move continues from the package (contract 26, section 6.2).
        Err(error)
            if *purpose == Purpose::Load
                && (soyeht_acp::rpc::is_session_missing(&error)
                    || state.loads_placed_session()) =>
        {
            session_lost(
                store,
                runtime,
                state,
                saved,
                changes,
                errors::adapter_cause(&error),
            )
        }
        Err(error) => {
            // The class of the failure, never its words, which can hold a path.
            soyeht_platform::log::event(
                "engine.session_open_refused",
                &[
                    ("purpose", &purpose.context()),
                    ("code", &error.code.to_string()),
                ],
            );
            Err(errors::adapter_failure(&error))
        }
    }
}

fn session_opened(
    store: &impl StorePort,
    state: &mut State,
    saved: &mut StoredPane,
    purpose: &Purpose,
    changes: &mut Changes,
    value: &Value,
) -> Result<()> {
    if *purpose == Purpose::Open {
        let id = session::session_id(value).map_err(native_error)?;
        if id.chars().count() > 128 {
            return Err(errors::invalid(
                "Native session ID exceeds the public protocol bound",
            ));
        }
        state.session_id = Some(id);
        // A session that exists now has not been told who the avatar is, unless its adapter took
        // the persona as the system prompt.
        super::persona::mark_pending(state);
    }
    if *purpose == Purpose::Load {
        // The replay replaces the stored transcript, so a prompt written while
        // it waited is gone; it is written again when it starts.
        state.early_rows = Default::default();
        changes.replay_messages = true;
        super::updates::finish_replayed_user(
            store,
            &saved.pane.pane_id,
            saved.pane.generation,
            state,
            changes,
        )?;
        transcript::complete(store, &saved.pane.pane_id, state, changes)?;
        super::subagents::disconnect_all(store, &saved.pane.pane_id, state, changes)?;
        changes.publish_replay = true;
        state.replay_role = None;
    }
    if value.get("configOptions").is_some()
        || value.get("modes").is_some()
        || *purpose == Purpose::Open
    {
        let options = Options::from_response(value).map_err(native_error)?;
        let previous = std::mem::take(&mut state.options);
        super::configuration::open_session(state, options)?;
        if *purpose == Purpose::Open {
            super::configuration::keep_model_and_effort(state, &previous);
        }
    }
    state.phase = Phase::Ready;
    // A pane with an open session waits for a prompt; it is not still starting.
    saved.pane.state = PaneState::Idle;
    saved.pane.phrase = "Agent session ready".into();
    changes.events.push(pending(&PaneSessionStartedDraft {
        pane_id: saved.pane.pane_id.clone(),
        harness: state.launch.id.clone(),
        version: initialized_version(state)?.into(),
        session_id: state
            .session_id
            .clone()
            .ok_or_else(|| errors::internal("Started session has no id"))?,
        generation: saved.pane.generation,
        options: state.options.values.clone(),
    })?);
    Ok(())
}

/// What the transcript says when a lost session is replaced and its pane had said something: the
/// new session starts from the continuation package (contract 04 section 6).
const LOST_CONTINUING: &str = "Native session lost; continuing with the latest messages";
/// What it says when the pane had said nothing, so there was nothing to carry.
const LOST_NEW_SESSION: &str = "Native session lost; opening a new session";
/// What it says when the package could not be queued (the log says why).
const LOST_NOT_CARRIED: &str =
    "Native session lost; opening a new session, and the latest messages could not be carried";

pub(super) fn session_lost(
    store: &(impl StorePort + TaskStorePort),
    runtime: &Runtime<'_>,
    state: &mut State,
    saved: &StoredPane,
    changes: &mut Changes,
    reason: String,
) -> Result<()> {
    record_lost(store, runtime.timestamp, state, saved, changes, reason)?;
    open(store, runtime, state, saved, changes)
}

/// What the loss of a session is, before a new one is opened: the package queued, the event and
/// the line of the transcript, and the pane with no session. A harness that stops while it loads
/// the session a move placed ends here too, and opens its new session at its next start.
pub(super) fn record_lost(
    store: &(impl StorePort + TaskStorePort),
    timestamp: &str,
    state: &mut State,
    saved: &StoredPane,
    changes: &mut Changes,
    reason: String,
) -> Result<()> {
    changes.clear_replay = true;
    state.forget_open_messages();
    // The discarded replay may have reported subagents; none of them exist.
    super::subagents::forget_all(state);
    state.replay_role = None;
    let text = match handover::carry_latest_messages(store, timestamp, state, saved)? {
        Carried::Package => LOST_CONTINUING,
        Carried::Nothing => LOST_NEW_SESSION,
        Carried::Failed => LOST_NOT_CARRIED,
    };
    changes.events.push((
        event::PANE_SESSION_LOST.into(),
        json!({"paneId":saved.pane.pane_id,"reason":reason,"recovery":"new_session"}),
    ));
    changes.messages.push(transcript::new_message(
        state,
        saved.pane.generation,
        TranscriptRole::System,
        TranscriptKind::System,
        text.into(),
        true,
    )?);
    state.session_id = None;
    state.has_finished_turn = false;
    Ok(())
}

/// How a turn ended, as the agent said; a reason this engine does not know is refused.
fn decode_stop_reason(value: &Value) -> Result<TurnStopReason> {
    let reason = session::stop_reason(value).map_err(native_error)?;
    serde_json::from_value(Value::String(reason.to_owned()))
        .map_err(|_| errors::internal("Unknown stop reason"))
}

pub(crate) fn prompt_response(
    store: &impl StorePort,
    state: &mut State,
    saved: &mut StoredPane,
    context: &str,
    changes: &mut Changes,
    result: NativeResult,
    (now_ms, timestamp): (i64, &str),
) -> Result<()> {
    if state
        .active
        .as_ref()
        .map(|prompt| prompt.prompt_id.as_str())
        != Some(context)
    {
        return Err(errors::internal("Prompt response belongs to another turn"));
    }
    super::persona::answered(state, context, result.is_ok());
    let cancel_requested = state.cancel_at_ms.is_some();
    let authentication_required = matches!(
        &result,
        Err(error) if soyeht_acp::rpc::is_auth_required(error)
    );
    let reason = match result {
        Ok(value) => {
            let reason = decode_stop_reason(&value)?;
            match prompt_errors::rejected_model_reply(store, &saved.pane.pane_id, state)? {
                Some(reply) if reason == TurnStopReason::EndTurn => {
                    let failure = prompt_errors::Failure::RejectedModelReply;
                    prompt_errors::report(
                        store, saved, state, changes, &reply, failure, timestamp,
                    )?;
                    TurnStopReason::Error
                }
                _ => reason,
            }
        }
        Err(error) => {
            let clean = prompt_errors::reason(&error);
            let failure = prompt_errors::Failure::Rpc(error.code);
            prompt_errors::report(store, saved, state, changes, &clean, failure, timestamp)?;
            TurnStopReason::Error
        }
    };
    let pane = &saved.pane.pane_id;
    super::questions::decide_open_of_ended_turn(store, pane, state, changes, timestamp)?;
    // An agent that dropped the cancel ran its turn to the end; one that answered it with an
    // error was cancelled all the same.
    let cancelled =
        reason == TurnStopReason::Cancelled || cancel_requested && reason == TurnStopReason::Error;
    transcript::complete_turn(store, pane, state, changes, cancelled)?;
    let for_ceiling = std::mem::take(&mut state.cancelled_for_ceiling);
    if cancel_requested && reason == TurnStopReason::Cancelled {
        let notice = if for_ceiling {
            super::configuration::MODE_CEILING_CANCELLED
        } else {
            super::queued_cancel::CANCELLED_NOTICE
        };
        changes.messages.push(transcript::new_message(
            state,
            saved.pane.generation,
            TranscriptRole::System,
            TranscriptKind::System,
            notice.into(),
            true,
        )?);
    }
    state.active = None;
    state.active_output_observed = true;
    state.active_silent_since_ms = None;
    state.cancel_at_ms = None;
    state.has_finished_turn = true;
    if !matches!(reason, TurnStopReason::Error | TurnStopReason::Cancelled) {
        state.auth_required = false;
    }
    saved.pane.state = PaneState::Idle;
    saved.pane.phrase = "Agent turn ended".into();
    changes.events.push(turn_ended(
        &saved.pane.pane_id,
        context.into(),
        reason.clone(),
    )?);
    super::carried::settle(&saved.pane.pane_id, state, &reason, now_ms, changes)?;
    if authentication_required {
        needs_login(state, saved, changes)?;
    }
    Ok(())
}

pub fn response(
    store: &(impl StorePort + TaskStorePort),
    runtime: &Runtime<'_>,
    state: &mut State,
    saved: &mut StoredPane,
    message: Message,
    changes: &mut Changes,
) -> Result<()> {
    let (request, result) = state.client.response(message).map_err(native_error)?;
    match Purpose::parse(&request.context) {
        Purpose::Authenticate => {
            return auth_response(state, saved, changes, result);
        }
        Purpose::Reauthenticate => {
            return reauthentication_response(store, runtime, state, saved, changes, result);
        }
        Purpose::Logout => {
            return super::account::logout_response(
                state,
                saved,
                changes,
                result.map(|_| ()).map_err(|error| error.cause()),
            );
        }
        Purpose::Initialize => {
            return initialize_response(store, runtime, state, saved, changes, result);
        }
        Purpose::Probe(ProbeStep::New) => {
            return probe_new_response(state, saved, changes, result, runtime.now_ms);
        }
        Purpose::Probe(_) => {
            return probe_response(
                state,
                saved,
                &request,
                changes,
                result,
                runtime.now_ms,
                runtime.timestamp,
            );
        }
        purpose @ (Purpose::Open | Purpose::Load) => {
            return session_response(store, runtime, state, saved, &purpose, changes, result);
        }
        Purpose::Identified(_) => {}
    }
    if request.method == "session/prompt" {
        return prompt_response(
            store,
            state,
            saved,
            &request.context,
            changes,
            result,
            (runtime.now_ms, runtime.timestamp),
        );
    }
    if let Some(operation) = state
        .operation
        .clone()
        .filter(|operation| operation.operation_id == request.context)
    {
        finish_configuration(state, saved, &request.method, operation, result, changes)?;
        return Ok(());
    }
    Err(errors::invalid("Unexpected ACP response context"))
}

#[cfg(test)]
mod tests;
