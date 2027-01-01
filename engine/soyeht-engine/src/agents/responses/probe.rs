//! The answers of the disposable session that finds which optional methods a harness has.

use super::{NativeResult, call};
use crate::{
    agents::{
        Changes, native_error,
        purpose::{ProbeStep, Purpose},
        sign_in::needs_login,
        state::{Phase, State},
    },
    errors::{self, Result},
    model::StoredPane,
};
use serde_json::json;
use soyeht_acp::{client, config::Options, session};
use soyeht_protocol::{ProbeCapability, ProbeResult};

pub(super) fn probe_new_response(
    state: &mut State,
    saved: &mut StoredPane,
    changes: &mut Changes,
    result: NativeResult,
    now_ms: i64,
) -> Result<()> {
    match result {
        Ok(value) => {
            state.probe_session_id = Some(session::session_id(&value).map_err(native_error)?);
            state.probe_options = Options::from_response(&value).map_err(native_error)?;
            state.phase = Phase::ProbeList;
            call(
                state,
                changes,
                "session/list",
                json!({}),
                &Purpose::Probe(ProbeStep::List),
                now_ms,
            )
        }
        Err(error) if soyeht_acp::rpc::is_auth_required(&error) => {
            needs_login(state, saved, changes)
        }
        Err(error) => Err(errors::adapter_failure(&error)),
    }
}

pub(super) fn probe_response(
    state: &mut State,
    saved: &StoredPane,
    request: &client::Call,
    changes: &mut Changes,
    result: NativeResult,
    now_ms: i64,
    timestamp: &str,
) -> Result<()> {
    let Purpose::Probe(step) = Purpose::parse(&request.context) else {
        return Err(errors::internal("Unknown probe response"));
    };
    let mut classified = session::probe_result(result.as_ref());
    if step == ProbeStep::Config
        && let Ok(value) = &result
    {
        let confirmed = request.params["configId"]
            .as_str()
            .zip(
                serde_json::from_value::<soyeht_protocol::ConfigValue>(
                    request.params["value"].clone(),
                )
                .ok(),
            )
            .is_some_and(|(id, desired)| {
                state
                    .probe_options
                    .confirmed(Some(&request.method), id, &desired, value)
                    .is_ok()
            });
        if !confirmed {
            classified = ProbeResult::Inconclusive;
        }
    }
    changes.probes.push(ProbeCapability {
        method: request.method.clone(),
        result: classified,
        checked_at: timestamp.into(),
    });
    let id = state
        .probe_session_id
        .clone()
        .ok_or_else(|| errors::internal("Probe has no disposable session"))?;
    match step {
        ProbeStep::List => {
            state.phase = Phase::ProbeLoad;
            call(
                state,
                changes,
                "session/load",
                client::load_session(&saved.pane.cwd, &id),
                &Purpose::Probe(ProbeStep::Load),
                now_ms,
            )
        }
        ProbeStep::Load => probe_configuration(state, changes, &id, now_ms, timestamp),
        ProbeStep::Config => {
            state.phase = Phase::RestartAfterProbe;
            Ok(())
        }
        ProbeStep::New => Err(errors::internal("Unknown probe response")),
    }
}

fn probe_configuration(
    state: &mut State,
    changes: &mut Changes,
    session_id: &str,
    now_ms: i64,
    timestamp: &str,
) -> Result<()> {
    let option = state
        .probe_options
        .values
        .iter()
        .find(|option| {
            state.probe_options.routes.get(&option.id)
                == Some(&soyeht_acp::config::Route::ConfigOption)
        })
        .cloned();
    if let Some(option) = option {
        state.phase = Phase::ProbeConfig;
        let (method, params) = state
            .probe_options
            .request(session_id, &option.id, &option.current_value)
            .map_err(native_error)?
            .ok_or_else(|| errors::internal("A native option has no native request"))?;
        call(
            state,
            changes,
            method,
            params,
            &Purpose::Probe(ProbeStep::Config),
            now_ms,
        )
    } else {
        // No advertised option supplies valid probe parameters. This is
        // inconclusive, never evidence of a missing method.
        changes.probes.push(ProbeCapability {
            method: "session/set_config_option".into(),
            result: ProbeResult::Inconclusive,
            checked_at: timestamp.into(),
        });
        state.phase = Phase::RestartAfterProbe;
        Ok(())
    }
}
