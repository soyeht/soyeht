//! `pane.session.reset` (contract 19, section 6.1): a person starts the conversation of a
//! workspace's avatar pane over. The pane stays (its name, role, avatar, harness, model, effort and mode), and the
//! conversation goes: the running turn is cancelled, the queued messages and the transcript are
//! dropped, and a new process of the same harness opens a new session with nothing carried over.

use super::{
    Changes,
    configuration::requested_option,
    methods::{queued, resume_queue},
    questions,
    sign_in::signing_in,
    state::{Phase, State},
};
use crate::{
    core::Core,
    errors::{self, Result},
    model::{self, StoredPane, to_value, turn_ended},
    ports::StorePort,
};
use serde_json::{Value, json};
use soyeht_protocol::{
    PaneSessionResetDraft, PaneSessionResetParams, PaneSessionResetResult, PaneState,
    TurnStopReason, method, ndjson::Decoder,
};
use uuid::Uuid;

pub(super) fn session_reset(core: &mut Core, connection: &str, raw: &Value) -> Result<Value> {
    if let Some(result) = core.repeated_mutation(connection, method::PANE_SESSION_RESET, raw)? {
        return Ok(result);
    }
    let params: PaneSessionResetParams = serde_json::from_value(raw.clone())
        .map_err(|_| errors::invalid("Invalid conversation reset parameters"))?;
    let pane = params.pane_id.as_str();
    let state = core.agent_state(pane)?;
    let saved = core.pane(pane)?.stored.clone();
    crate::moves::refuse_busy(&saved.pane)?;
    // The avatar's pane learns what it is from its persona, which a new session is given
    // again; another pane's instructions were messages of the conversation that would go.
    if !state.avatar {
        return Err(errors::invalid(
            "Only a workspace's avatar pane can start its conversation over",
        ));
    }
    if core.agents.switch(pane).is_some()
        || state.harness_switch.is_some()
        || state.operation.is_some()
        || state.phase != Phase::Ready
        // A sign-in replacing the account keeps the pane ready, and its terminal is the pane's.
        || signing_in(&state)
    {
        return Err(errors::pane_busy("Another agent operation is pending"));
    }

    // Before anything is stored: without the link the new process cannot start.
    core.supervisor()?;
    decide_open_requests(core, pane)?;
    let mut saved = core.pane(pane)?.stored.clone();
    let mut state = core.agent_state(pane)?;
    let retire_instance = saved.instance_id.clone().zip(saved.supervisor_id.clone());
    let replaced = saved.instance_id.clone();
    let mut changes = Changes {
        clear_attention: true,
        clear_transcript: true,
        retire_instance,
        ..Changes::default()
    };
    // Only with the reset: see `decide_open_requests`.
    end_active_turn(pane, &mut state, &mut changes, TurnStopReason::Cancelled)?;
    let fresh = started_over(&state)?;
    changes
        .events
        .push(queued(pane, &fresh, core.now_ms(), None)?);
    resume_queue(pane, &mut state, &mut changes);
    next_process(&mut saved, core.pane(pane)?.screen.next_offset())?;
    changes.events.push(model::pending(&PaneSessionResetDraft {
        pane_id: pane.to_owned(),
        generation: saved.pane.generation,
    })?);
    saved.pane.state = PaneState::Starting;
    saved.pane.phrase = "Starting a new conversation".into();
    saved.pane.title = None;
    let result = core
        .commit_agent(
            saved,
            fresh,
            changes,
            Some((connection, method::PANE_SESSION_RESET, raw)),
            to_value(&PaneSessionResetResult {
                pane_id: pane.to_owned(),
            })?,
        )?
        .result;
    // Only once the reset is stored: a commit that fails leaves the process running. A close
    // that fails is tried again, and the new process starts after this one has been sent.
    if let Some(instance_id) = &replaced {
        core.close_process(instance_id);
    }
    errors::invariant(
        core.agents.get_mut(pane),
        "Agent runtime disappeared during a conversation reset",
    )?
    .decoder = Decoder::new(0);
    core.spawn_after(pane, replaced.as_deref())?;
    Ok(result)
}

/// Decides what the running turn has open, under the generation of the process that asked: a
/// decision cannot be stored under the next one, so it is a commit of its own, as when a lost
/// process is recovered (`lifecycle`). The turn itself ends with the reset: should that one fail,
/// the process has its answers and the turn is still the one it runs.
fn decide_open_requests(core: &mut Core, pane: &str) -> Result<()> {
    let open = core.store.agent_open_requests(pane);
    if open.map_err(errors::storage)?.is_empty() {
        return Ok(());
    }
    let mut saved = core.pane(pane)?.stored.clone();
    let mut state = core.agent_state(pane)?;
    let mut changes = Changes::default();
    questions::decide_open_as_system(
        &core.store,
        pane,
        &mut state,
        &mut changes,
        &core.timestamp(),
    )?;
    // As when a person answers the last one: nothing is left to wait for.
    if state.active.is_some() {
        super::show_working(&mut saved.pane);
    }
    core.commit_agent(saved, state, changes, None, json!({}))?;
    Ok(())
}

/// Ends the turn that runs, if one does, as `reason`: the process it ran in is going away.
pub(super) fn end_active_turn(
    pane: &str,
    state: &mut State,
    changes: &mut Changes,
    reason: TurnStopReason,
) -> Result<()> {
    if let Some(prompt) = state.active.take() {
        changes
            .events
            .push(turn_ended(pane, prompt.prompt_id, reason)?);
    }
    Ok(())
}

/// Gives `saved` the identity of its next agent process: a new instance and generation, with no
/// process behind it yet, whose output starts at `sequence_base`.
pub(super) fn next_process(saved: &mut StoredPane, sequence_base: u64) -> Result<()> {
    saved.instance_key = Uuid::new_v4().to_string();
    saved.pane.generation = saved
        .pane
        .generation
        .checked_add(1)
        .ok_or_else(|| errors::internal("Pane generation exhausted"))?;
    saved.instance_id = None;
    saved.supervisor_id = None;
    saved.pane.pid = None;
    saved.sequence_base = sequence_base;
    Ok(())
}

/// The state of the pane's next conversation: a new agent state, with only what belongs to the
/// pane and not to the conversation carried over. A field added to `State` starts empty here.
fn started_over(old: &State) -> Result<State> {
    let mut fresh = State::new(
        old.launch.clone(),
        old.binary_digest.clone(),
        old.mode.clone(),
    )?;
    fresh.fingerprint.clone_from(&old.fingerprint);
    fresh.mcp_role = old.mcp_role.clone();
    fresh.mcp_enabled = old.mcp_enabled;
    fresh.avatar = old.avatar;
    // `open_session` checks it again for the new session.
    fresh.mode_ceiling.clone_from(&old.mode_ceiling);
    // Sequence numbers never repeat in a pane.
    fresh.next_message_seq = old.next_message_seq;
    fresh.queue_revision = old.queue_revision.saturating_add(1);
    fresh.retired_processes.clone_from(&old.retired_processes);
    fresh
        .retired_processes
        .extend(old.terminals.values().filter_map(|t| t.retirement()));
    // The model and effort the person was on, asked of the new session before its first turn.
    for key in ["model", "effort"] {
        if let Some(option) = requested_option(&old.options, key) {
            fresh
                .requested_options
                .insert(key.to_owned(), option.current_value.clone());
        }
    }
    Ok(fresh)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_panes::{Answering, core_with_agent, human_client};
    use soyeht_ptyd::wire::{Instance, Request, Response};
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };

    #[test]
    fn repeated_session_reset_replays_without_killing_or_spawning_again() {
        let (mut core, directory) = core_with_agent(&[]);
        let (conn, _rx) = human_client(&mut core);
        core.clients.get_mut(&conn).unwrap().scope = "local:test".into();
        let spawns = Arc::new(AtomicUsize::new(0));
        let closes = Arc::new(AtomicUsize::new(0));
        let (s, c) = (Arc::clone(&spawns), Arc::clone(&closes));
        core.link_supervisor(Box::new(Answering(move |request| match request {
            Request::Spawn(spawn) => {
                let n = s.fetch_add(1, Ordering::SeqCst) + 1;
                Ok(Response::Instance(Instance {
                    instance_id: format!("inst-{n}"),
                    supervisor_id: "answering".into(),
                    spawn,
                    pid: 7,
                    closed: false,
                    exit_code: None,
                }))
            }
            Request::Close { .. } => {
                c.fetch_add(1, Ordering::SeqCst);
                Ok(Response::Ok)
            }
            _ => Ok(Response::Ok),
        })));
        core.agents.get_mut("agent").unwrap().state.avatar = true;
        let stored = &mut core.panes.get_mut("agent").unwrap().stored;
        stored.instance_id = Some("inst-0".into());
        stored.supervisor_id = Some("answering".into());

        let params = json!({"paneId": "agent", "idempotencyKey": "reset-1"});
        let first = core
            .agent_method(&conn, method::PANE_SESSION_RESET, &params)
            .unwrap();
        assert_eq!(first, json!({"paneId": "agent"}));
        assert_eq!(closes.load(Ordering::SeqCst), 1);
        assert_eq!(spawns.load(Ordering::SeqCst), 1);

        // Retry while the new conversation is still starting.
        let while_starting = core
            .agent_method(&conn, method::PANE_SESSION_RESET, &params)
            .unwrap();
        assert_eq!(while_starting, first);

        // Retry after the new conversation is ready.
        core.agents.get_mut("agent").unwrap().state.phase = Phase::Ready;
        let generation = core.panes["agent"].stored.pane.generation;
        let after_ready = core
            .agent_method(&conn, method::PANE_SESSION_RESET, &params)
            .unwrap();
        assert_eq!(after_ready, first);
        assert_eq!(closes.load(Ordering::SeqCst), 1);
        assert_eq!(spawns.load(Ordering::SeqCst), 1);
        assert_eq!(core.panes["agent"].stored.pane.generation, generation);
        crate::test_paths::remove_after(core, directory);
    }

    #[test]
    fn a_reset_without_the_supervisor_stores_and_tells_nothing() {
        let (mut core, directory) = core_with_agent(&[]);
        let (conn, mut rx) = human_client(&mut core);
        let client = core.clients.get_mut(&conn).unwrap();
        client.scope = "local:test".into();
        client.events = true;
        core.agents.get_mut("agent").unwrap().state.avatar = true;
        core.ptyd = None;
        let generation = core.panes["agent"].stored.pane.generation;
        crate::test_panes::notifications(&mut rx);

        let params = json!({"paneId": "agent", "idempotencyKey": "reset-down"});
        let error = core
            .agent_method(&conn, method::PANE_SESSION_RESET, &params)
            .unwrap_err();
        assert_eq!(
            errors::kind(&error),
            soyeht_protocol::ErrorKind::PtydUnavailable
        );
        assert_eq!(core.panes["agent"].stored.pane.generation, generation);
        assert_ne!(core.panes["agent"].stored.pane.state, PaneState::Starting);
        assert!(crate::test_panes::notifications(&mut rx).is_empty());
        assert!(
            core.store
                .idempotency_receipt("local:test", "reset-down")
                .unwrap()
                .is_none()
        );
        crate::test_paths::remove_after(core, directory);
    }
}
