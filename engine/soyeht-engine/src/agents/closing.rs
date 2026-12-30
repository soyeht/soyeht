//! Shared agent-close preparation used by both `pane.close` and `workspace.close`.

use super::{AgentPersistence, Changes, early_rows::EarlyRows, failures, reset, state::State};
use crate::{
    core::Core,
    errors::{self, Result},
    model::StoredPane,
    tasks::looping,
};
use serde_json::{Value, json};
use soyeht_protocol::{PaneState, PromptItem, TurnStopReason};
use soyeht_store::database::Change;
use std::collections::{BTreeMap, VecDeque};

pub(crate) struct PreparedAgentClose {
    pub(crate) saved: StoredPane,
    pub(crate) state: State,
    pub(crate) changes: Changes,
    pub(crate) stopped_before: bool,
    pub(crate) old_queue: VecDeque<PromptItem>,
    pub(crate) child_instances: Vec<String>,
    /// The key of the candidate of a harness switch that was still to be started.
    pub(crate) unstarted_candidate: Option<String>,
}

/// Builds the state, database changes, and child processes to close for an open agent pane.
/// `allow_harness_switch` is `true` for `workspace.close` and `false` for `pane.close`.
pub(crate) fn prepare(
    core: &Core,
    pane: &str,
    reason: &str,
    allow_harness_switch: bool,
) -> Result<PreparedAgentClose> {
    let mut state = core.agent_state(pane)?;
    let mut unstarted_candidate = None;
    if let Some(checkpoint) = state.harness_switch.take() {
        if !allow_harness_switch {
            return Err(errors::pane_busy("Harness switch is still pending"));
        }
        let started = core.agents.switch(pane);
        match started.and_then(|runtime| runtime.candidate_process()) {
            Some(process) => state.retired_processes.push(process),
            None => unstarted_candidate = Some(checkpoint.candidate_instance_key),
        }
        if core
            .store
            .idempotency_receipt(&checkpoint.user.scope, &checkpoint.user.key)
            .map_err(errors::storage)?
            .is_some()
        {
            state.operation_user = Some(checkpoint.user);
        }
    }
    let stopped_before = state.phase == super::state::Phase::Faulted;
    let old_queue = state.queue.clone();
    let task_owner_loss = core.task_owner_loss(pane, reason)?;
    let mut saved = core.pane(pane)?.stored.clone();
    let instance = saved.instance_id.clone();
    let child_instances: Vec<_> = state
        .terminals
        .values()
        .filter_map(|t| t.instance_id.clone())
        .collect();
    let mut changes = Changes {
        clear_attention: true,
        retire_instance: instance.zip(saved.supervisor_id.clone()),
        clear_replay: true,
        task_owner_loss,
        // Whoever closes the pane, it says nothing about how its harness starts.
        setup_unaffected: true,
        ..Changes::default()
    };
    changes.task_loop = looping::turned_off(core, pane)?;
    if changes.task_loop.is_some() {
        changes.events.push(looping::explicit_off(pane));
    }
    failures::settle_what_is_open(core, pane, &mut state, &mut changes)?;
    failures::refuse_operation(
        &mut state,
        &mut changes,
        "Agent pane was closed before confirmation",
    );
    state.operation = None;
    reset::end_active_turn(pane, &mut state, &mut changes, TurnStopReason::Cancelled)?;
    state.release_held_updates();
    state.phase = super::state::Phase::Faulted;
    drop_closed_state(&mut state);
    saved.pane.state = PaneState::Dead;
    saved.pane.phrase = "Agent pane closed".into();
    saved.pane.agent = Some(state.public(core.now_ms()));
    Ok(PreparedAgentClose {
        saved,
        state,
        changes,
        stopped_before,
        old_queue,
        child_instances,
        unstarted_candidate,
    })
}

/// Applies a prepared agent close inside a `workspace.close` transaction.
pub(crate) fn persist_with_workspace(
    tx: &Change<'_>,
    prepared: &PreparedAgentClose,
    events: &mut Vec<(String, Value)>,
) -> soyeht_store::database::Result<()> {
    let persistence = AgentPersistence {
        id: &prepared.saved.pane.pane_id,
        saved: &prepared.saved,
        state: &prepared.state,
        stopped_before: prepared.stopped_before,
        old_queue: &prepared.old_queue,
        changes: &prepared.changes,
        outgoing: &[],
        emit_attention: false,
    };
    let (_, agent_events) = persistence.apply(tx, prepared.changes.events.clone(), json!({}))?;
    events.extend(agent_events);
    Ok(())
}

/// Installs the committed closed agent state and returns its child and aborted-switch
/// processes, running cleanup even if an earlier post-commit step returns an error.
pub(crate) fn finish_with_workspace(
    core: &mut Core,
    prepared: PreparedAgentClose,
) -> (Vec<crate::panes::PaneProcess>, Option<errors::Error>) {
    let mut failure = prepared
        .changes
        .completed_user
        .as_ref()
        .and_then(|completion| core.publish_native_completion(completion).err());
    let id = prepared.saved.pane.pane_id.clone();
    if let Err(error) = core.install_committed_agent(&id, prepared.saved, prepared.state) {
        failure.get_or_insert(error);
    }
    let mut processes: Vec<_> = prepared
        .child_instances
        .into_iter()
        .map(crate::panes::PaneProcess::Recorded)
        .collect();
    core.agents.take_switch(&id);
    processes.extend(
        prepared
            .unstarted_candidate
            .map(crate::panes::PaneProcess::Unrecorded),
    );
    (processes, failure)
}

/// Drops runtime state a closed agent can never serve again while keeping the metadata and
/// terminal process keys still read by catalog lookups and supervisor reconciliation.
fn drop_closed_state(state: &mut State) {
    for terminal in state.terminals.values_mut() {
        terminal.bytes = String::new();
    }
    state.commands = Vec::new();
    state.queue = VecDeque::new();
    state.carried = Vec::new();
    state.subagents = BTreeMap::new();
    state.early_rows = EarlyRows::default();
    state.folded_waits = VecDeque::new();
}
