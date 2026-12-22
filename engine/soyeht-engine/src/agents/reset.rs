//! `pane.session.reset` (contract 19, section 6.1): a person starts the conversation of a
//! workspace's avatar pane over. The pane stays (its name, role, avatar, harness, model, effort and mode), and the
//! conversation goes: the running turn is cancelled, the queued messages and the transcript are
//! dropped, and a new process of the same harness opens a new session with nothing carried over.

use super::{
    Changes,
    configuration::requested_option,
    methods::{queued, resume_queue},
    state::{Phase, State},
};
use crate::{
    core::Core,
    errors::{self, Result},
    model::{StoredPane, to_value, turn_ended},
};
use serde_json::Value;
use soyeht_protocol::{
    PaneSessionResetParams, PaneSessionResetResult, PaneState, TurnStopReason, method,
    ndjson::Decoder,
};
use uuid::Uuid;

pub(super) fn session_reset(core: &mut Core, connection: &str, raw: &Value) -> Result<Value> {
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
    {
        return Err(errors::pane_busy("Another agent operation is pending"));
    }

    // The old process is closed, not answered: the retirement ledger holds it until the
    // supervisor says it is gone, and the new one starts after that close has been sent.
    let retire_instance = saved.instance_id.clone().zip(saved.supervisor_id.clone());
    let replaced = saved.instance_id.clone();
    if let Some(instance_id) = &replaced {
        core.close_process(instance_id);
    }
    let mut saved = core.pane(pane)?.stored.clone();
    let mut state = core.agent_state(pane)?;
    let mut changes = Changes {
        clear_attention: true,
        clear_transcript: true,
        retire_instance,
        ..Changes::default()
    };
    super::questions::decide_open_as_system(
        &core.store,
        pane,
        &mut state,
        &mut changes,
        &core.timestamp(),
    )?;
    // The answers and transcript lines of those decisions belong to what is being dropped.
    changes.outgoing.clear();
    changes.messages.clear();
    end_active_turn(pane, &mut state, &mut changes, TurnStopReason::Cancelled)?;
    let fresh = started_over(&state)?;
    changes
        .events
        .push(queued(pane, &fresh, core.now_ms(), None)?);
    resume_queue(pane, &mut state, &mut changes);
    next_process(&mut saved, core.pane(pane)?.screen.next_offset())?;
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
    errors::invariant(
        core.agents.get_mut(pane),
        "Agent runtime disappeared during a conversation reset",
    )?
    .decoder = Decoder::new(0);
    core.spawn_after(pane, replaced.as_deref())?;
    Ok(result)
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
