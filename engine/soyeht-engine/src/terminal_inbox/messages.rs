//! Wire surface of stored terminal messages: snapshot items, `pane.message` events,
//! `pane.message.paste`, `pane.message.dismiss`, `agent.message.status` and confirming pasted
//! messages (contract 29, sections 8 to 11).

use super::{arrival, notes, receives};
use crate::{
    agents::peer,
    core::Core,
    errors::{self, Result},
    model,
    rendered_view::inbox,
    terminal_harness,
};
use serde_json::Value;
use soyeht_protocol::{
    AgentMessageDelivery, AgentMessageReason, AgentMessageSource, AgentMessageStatusParams,
    AgentMessageStatusResult, PaneMessageDismissParams, PaneMessageDismissResult, PaneMessageEvent,
    TerminalMessageItem, TerminalMessageState as WireState, event, limits, method,
};
use soyeht_store::terminal_messages::{self, TerminalMessage, TerminalMessageState as StoreState};
use std::collections::{BTreeMap, BTreeSet};

/// Converts the store state to the wire enum.
fn to_wire_state(state: StoreState) -> WireState {
    match state {
        StoreState::Queued => WireState::Queued,
        StoreState::Typing => WireState::Typing,
        StoreState::Typed | StoreState::Handed => WireState::Typed,
        StoreState::Pasted => WireState::Pasted,
        StoreState::Delivered => WireState::Delivered,
        StoreState::Unconfirmed => WireState::Unconfirmed,
        StoreState::NeedsYou => WireState::NeedsYou,
        StoreState::Dismissed => WireState::Dismissed,
        StoreState::Expired => WireState::Expired,
        StoreState::Closed => WireState::Closed,
    }
}

pub(super) fn is_final(state: StoreState) -> bool {
    matches!(
        state,
        StoreState::Delivered
            | StoreState::Unconfirmed
            | StoreState::Dismissed
            | StoreState::Expired
            | StoreState::Closed
    )
}

/// The sending pane of an engine note on the wire, where the store has none.
const ENGINE_SOURCE: &str = "soyeht";

/// The `source` carried by a wire item for an engine note (which has no sending pane).
fn engine_source() -> AgentMessageSource {
    AgentMessageSource {
        pane_id: ENGINE_SOURCE.into(),
        name: "Soyeht".into(),
        harness: "Soyeht".into(),
        kind: None,
        workspace_name: None,
    }
}

/// Computes `(delivery, reason)` for `message`, which is `queued`: it waits while the pane runs no
/// harness, or another than the one it was sent to.
pub(super) fn queued_arrival(
    core: &Core,
    message: &TerminalMessage,
    ahead: bool,
) -> (AgentMessageDelivery, Option<AgentMessageReason>) {
    let recipient = &message.accepted.recipient;
    core.panes
        .get(&recipient.pane_id)
        .map(|running| &running.stored)
        .filter(|stored| !stored.closed && receives(&stored.pane))
        .filter(|_| inbox::harness_matches(core, &recipient.pane_id, &recipient.harness))
        .map_or(
            (
                AgentMessageDelivery::Waiting,
                Some(AgentMessageReason::NotRunning),
            ),
            |stored| arrival(core, &stored.pane, ahead),
        )
}

/// Whether an earlier active or queued message stands ahead of `message` in its pane's queue.
pub(super) fn is_ahead(core: &Core, message: &TerminalMessage) -> bool {
    let pane_id = &message.accepted.recipient.pane_id;
    if inbox::is_in_flight(core, pane_id) {
        return true;
    }
    let recipient = &message.accepted.recipient;
    // ignored: if the store read fails, treat no other message as ahead
    terminal_messages::queue_heads(&core.store, pane_id)
        .unwrap_or_default()
        .iter()
        .any(|head| {
            head.accepted.recipient.harness == recipient.harness
                && head.accepted.id != message.accepted.id
        })
}

/// Builds the wire `TerminalMessageItem` for `message`.
fn item_of(core: &Core, message: &TerminalMessage, ahead: bool) -> TerminalMessageItem {
    let reason = if message.state == StoreState::Queued {
        queued_arrival(core, message, ahead).1
    } else {
        None
    };
    let preview: String = message
        .accepted
        .text
        .chars()
        .take(limits::TERMINAL_MESSAGE_PREVIEW_CHARS)
        .collect();
    TerminalMessageItem {
        message_id: peer::message_label(&message.accepted.message_id),
        prompt_id: message.accepted.id.clone(),
        source: message
            .accepted
            .source
            .clone()
            .unwrap_or_else(engine_source),
        state: to_wire_state(message.state),
        reason,
        preview,
        accepted_at: model::timestamp_of(message.accepted.accepted_ms),
        attempts: message.attempts,
    }
}

/// Emits the transient `pane.message` event for `message` with a known `ahead`.
fn emit_item(core: &Core, message: &TerminalMessage, ahead: bool) {
    let event = PaneMessageEvent {
        pane_id: message.accepted.recipient.pane_id.clone(),
        message: item_of(core, message, ahead),
    };
    let sent =
        model::to_value(&event).and_then(|value| core.transient_event(event::PANE_MESSAGE, value));
    errors::log_if_failed("engine.pane_message_event_failed", sent);
}

/// Emits the transient `pane.message` event for `message`.
fn emit_message(core: &Core, message: &TerminalMessage) {
    let ahead = message.state == StoreState::Queued && is_ahead(core, message);
    emit_item(core, message, ahead);
}

/// The stored message `id`; a failed read is logged, and nothing is told of the message.
fn read(core: &Core, id: &str) -> Option<TerminalMessage> {
    match terminal_messages::by_id(&core.store, id).map_err(errors::storage) {
        Ok(message) => message,
        Err(error) => {
            errors::log_if_failed("engine.terminal_message_read_failed", Err(error));
            None
        }
    }
}

/// The message `id` was accepted: tells the apps, and has its sender told when it waits long.
pub(crate) fn on_accepted(core: &mut Core, id: &str) {
    if let Some(message) = read(core, id) {
        emit_message(core, &message);
        notes::accepted(core, &message);
    }
}

/// The state of the message `id` was committed: tells the apps, and its sender when it went
/// wrong, and forgets a pane whose last message this was.
pub(crate) fn on_state_changed(core: &mut Core, id: &str) {
    on_ended(core, std::slice::from_ref(&id));
}

/// [`on_state_changed`] for each message that one commit changed. The others of a pane hear of it
/// once.
pub(crate) fn on_ended(core: &mut Core, ids: &[impl AsRef<str>]) {
    let mut panes = BTreeSet::new();
    for id in ids {
        let Some(message) = read(core, id.as_ref()) else {
            continue;
        };
        emit_message(core, &message);
        notes::on_state_changed(core, &message);
        if !matches!(
            message.state,
            StoreState::Typing | StoreState::Typed | StoreState::Handed
        ) {
            panes.insert(message.accepted.recipient.pane_id);
        }
    }
    for pane_id in &panes {
        match terminal_messages::has_non_final(&core.store, pane_id) {
            Ok(false) => inbox::drop_open(core, pane_id),
            Ok(true) => reason_changed(core, pane_id),
            // ignored: the pane is only looked at once more than it needs.
            Err(_) => {}
        }
    }
}

/// Called first in `reconcile_on_restart`: reads which senders were told, and the escalation timers
/// of queued messages.
pub(crate) fn on_restart(core: &mut Core) {
    notes::load_on_restart(core);
}

/// Emits `pane.message` for every queued message of `pane_id` when a cheap state change (turn
/// start/end, question asked/settled, another harness) may have changed its `reason`.
pub(crate) fn reason_changed(core: &Core, pane_id: &str) {
    if !inbox::has_waiting(core, pane_id) {
        return;
    }
    let in_flight = inbox::is_in_flight(core, pane_id);
    let mut seen_queued = BTreeSet::new();
    // ignored: a snapshot tells the reasons anew.
    let queued = terminal_messages::queued(&core.store, pane_id).unwrap_or_default();
    for message in &queued {
        let ahead = in_flight || !seen_queued.insert(message.accepted.recipient.harness.as_str());
        emit_item(core, message, ahead);
    }
}

/// Attaches `terminalMessages` to snapshot panes in at most one database read (zero reads when
/// no pane has an open or pasted message).
pub(crate) fn snapshot_panes(core: &Core, panes: &mut [Value]) -> Result<()> {
    if !inbox::has_open(core) {
        return Ok(());
    }
    let rows = terminal_messages::non_final(&core.store).map_err(errors::storage)?;
    if rows.is_empty() {
        return Ok(());
    }
    let mut by_pane: BTreeMap<String, Vec<TerminalMessage>> = BTreeMap::new();
    for row in rows {
        by_pane
            .entry(row.accepted.recipient.pane_id.clone())
            .or_default()
            .push(row);
    }
    for pane in panes {
        let Some(pane_id) = pane.get("paneId").and_then(Value::as_str) else {
            continue;
        };
        let Some(mut messages) = by_pane.remove(pane_id) else {
            continue;
        };
        let in_flight = messages.iter().any(|m| {
            matches!(
                m.state,
                StoreState::Typing | StoreState::Typed | StoreState::Handed
            )
        });
        // The newest that only wait make room: one that needs the person is never left out.
        while messages.len() > limits::TERMINAL_MESSAGES_PENDING {
            let waits = |message: &TerminalMessage| message.state == StoreState::Queued;
            let last = messages.len() - 1;
            messages.remove(messages.iter().rposition(waits).unwrap_or(last));
        }
        let mut seen_queued = BTreeSet::new();
        let mut items = Vec::with_capacity(messages.len());
        for message in &messages {
            let ahead = in_flight
                || (message.state == StoreState::Queued
                    && !seen_queued.insert(message.accepted.recipient.harness.as_str()));
            items.push(item_of(core, message, ahead));
        }
        if !items.is_empty() {
            pane["terminalMessages"] = model::to_value(&items)?;
        }
    }
    Ok(())
}

/// `pane.message.dismiss`: dismisses one message by `messageId` or all dismissible messages from
/// `sourcePaneId` (exactly one), then lets the next waiting message go.
pub(super) fn dismiss(core: &mut Core, connection: &str, params: &Value) -> Result<Value> {
    let req: PaneMessageDismissParams = model::typed_params(params)?;
    let pane_id = req.pane_id.as_str();
    if core
        .panes
        .get(pane_id)
        .is_none_or(|pane| pane.stored.closed)
    {
        return Err(errors::not_found("Pane not found"));
    }
    let now_ms = core.now_ms();
    let (dismissed_ids, labels) = match (req.message_id.as_deref(), req.source_pane_id.as_deref()) {
        (Some(raw_id), None) => {
            let short_id = peer::parse_message_id(raw_id)
                .ok_or_else(|| errors::not_found("Message not found"))?;
            let stored = terminal_messages::received(&core.store, pane_id, &short_id)
                .map_err(errors::storage)?
                .ok_or_else(|| errors::not_found("Message not found"))?;
            if !matches!(
                stored.state,
                StoreState::Queued | StoreState::Pasted | StoreState::NeedsYou
            ) {
                return Err(errors::stale_reference(
                    "The message cannot be dismissed in its current state",
                ));
            }
            let prompt_id = stored.accepted.id;
            let label = peer::message_label(&stored.accepted.message_id);
            let result = model::to_value(&PaneMessageDismissResult {
                message_ids: vec![label.clone()],
            })?;
            let mut changed = false;
            let committed =
                core.mutate(connection, method::PANE_MESSAGE_DISMISS, params, |tx| {
                    changed = terminal_messages::dismiss_one_in(tx, &prompt_id, now_ms)?;
                    Ok((result, Vec::new()))
                })?;
            if !committed.repeated && !changed {
                return Err(errors::stale_reference(
                    "The message cannot be dismissed in its current state",
                ));
            }
            let ids = if changed { vec![prompt_id] } else { Vec::new() };
            (ids, committed.result)
        }
        (None, Some(source_pane_id)) => {
            let mut ids = Vec::new();
            let sender = (source_pane_id != ENGINE_SOURCE).then_some(source_pane_id);
            let committed =
                core.mutate(connection, method::PANE_MESSAGE_DISMISS, params, |tx| {
                    let pairs = terminal_messages::dismiss_sender_in(tx, pane_id, sender, now_ms)?;
                    let mut labels = Vec::with_capacity(pairs.len());
                    for (id, short_id) in pairs {
                        ids.push(id);
                        labels.push(peer::message_label(&short_id));
                    }
                    let result = model::to_value(&PaneMessageDismissResult {
                        message_ids: labels,
                    })
                    .map_err(|_| soyeht_store::Error::InvalidTerminalMessage)?;
                    Ok((result, Vec::new()))
                })?;
            (ids, committed.result)
        }
        _ => {
            return Err(errors::invalid(
                "Give exactly one of messageId and sourcePaneId",
            ));
        }
    };
    on_ended(core, &dismissed_ids);
    if !dismissed_ids.is_empty() {
        inbox::try_type(core, pane_id);
    }
    Ok(labels)
}

/// `agent.message.status`: returns the status of a stored terminal message to its sending pane
/// or to the person; anyone else gets `not_found`.
pub(super) fn status(core: &Core, connection: &str, params: &Value) -> Result<Value> {
    let req: AgentMessageStatusParams = model::typed_params(params)?;
    let actor = core
        .clients
        .get(connection)
        .and_then(|client| client.actor.as_ref())
        .ok_or_else(|| errors::unauthorized("Handshake required"))?;
    let short_id = peer::parse_message_id(&req.message_id)
        .ok_or_else(|| errors::not_found("Message not found"))?;
    let stored = terminal_messages::by_message_id(&core.store, &short_id)
        .map_err(errors::storage)?
        .ok_or_else(|| errors::not_found("Message not found"))?;
    if !actor.role.is_person() {
        let sender_id = stored
            .accepted
            .source
            .as_ref()
            .map(|source| source.pane_id.as_str());
        if actor.pane_id.as_deref() != sender_id || sender_id.is_none() {
            return Err(errors::not_found("Message not found"));
        }
    }
    let pane_id = &stored.accepted.recipient.pane_id;
    let (delivery, reason) = if stored.state == StoreState::Queued {
        let (delivery, reason) = queued_arrival(core, &stored, is_ahead(core, &stored));
        (Some(delivery), reason)
    } else {
        (None, None)
    };
    let confirmable = core
        .panes
        .get(pane_id)
        .filter(|pane| !pane.stored.closed)
        .is_some_and(|pane| terminal_harness::told_by_hooks(core, &pane.stored.pane));
    model::to_value(&AgentMessageStatusResult {
        message_id: peer::message_label(&stored.accepted.message_id),
        prompt_id: stored.accepted.id,
        recipient: stored.accepted.recipient,
        state: to_wire_state(stored.state),
        delivery,
        reason,
        attempts: stored.attempts,
        accepted_at: model::timestamp_of(stored.accepted.accepted_ms),
        changed_at: model::timestamp_of(stored.changed_ms),
        confirmable,
    })
}
