//! Notes to the sender of a terminal message (contract 29, R24): one at the first of `needs_you`,
//! `expired`, `dismissed` and `closed`, and one when a message is still `queued`
//! `TERMINAL_ESCALATE_SEC` after acceptance.

use super::{TTL_MS, arrival, messages, receives};
use crate::{
    agents::{Changes, methods, peer},
    core::Core,
    errors::{self, Result},
    ports::StorePort,
    rendered_view::inbox,
    text_reduction,
    tick_due::Next,
};
use serde_json::json;
use soyeht_protocol::{AgentMessageSource, PaneMode, PaneState, PromptOrigin, limits};
use soyeht_store::terminal_messages::{
    self, NewTerminalMessage, TerminalMessage, TerminalMessageState as StoreState,
};
use std::collections::{BTreeMap, BTreeSet};
use uuid::Uuid;

/// How long a message stays `queued` before one escalation note is sent to its sender.
const ESCALATE_MS: i64 = limits::TERMINAL_ESCALATE_SEC as i64 * 1_000;

/// What the engine has to tell the senders, and when. With no message waiting, the tick does
/// nothing and reads nothing from the database.
#[derive(Default)]
pub(crate) struct Notes {
    /// The messages left for the person whose sender was told so: their end is not told again.
    needs_you: BTreeSet<String>,
    /// The messages whose escalation note has already been sent.
    escalated: BTreeSet<String>,
    /// When the sender of each queued message is told that it still waits.
    waiting: BTreeMap<String, i64>,
    /// When the oldest message that can expire does; none while no message can.
    expires_ms: Option<i64>,
}

/// Reloads, after an engine restart, when the senders of `queued` messages are told, whose
/// `needs_you` was told already, and has the tick look for what expired meanwhile.
pub(super) fn load_on_restart(core: &mut Core) {
    let read = |state| terminal_messages::with_source(&core.store, state).map_err(errors::storage);
    let rows = read(StoreState::Queued).and_then(|rows| Ok((rows, read(StoreState::NeedsYou)?)));
    let (rows, told) = match rows {
        Ok(rows) => rows,
        Err(error) => {
            errors::log_if_failed("engine.terminal_message_restart_failed", Err(error));
            return;
        }
    };
    let now = core.now_ms();
    let notes = &mut core.tick_state_mut().terminal_messages;
    for (id, accepted_ms) in rows {
        let due_ms = accepted_ms.saturating_add(ESCALATE_MS);
        if due_ms > now {
            notes.waiting.insert(id, due_ms);
        } else {
            // The sender of an older one was told before the restart.
            notes.escalated.insert(id);
        }
    }
    notes.needs_you.extend(told.into_iter().map(|(id, _)| id));
    notes.expires_ms = Some(now);
}

/// Records when `message` expires, if sooner than what is already scheduled.
fn track_expiry(core: &mut Core, message: &TerminalMessage) {
    let at = message.accepted.accepted_ms.saturating_add(TTL_MS);
    let notes = &mut core.tick_state_mut().terminal_messages;
    notes.expires_ms = Some(notes.expires_ms.map_or(at, |soonest| soonest.min(at)));
}

/// A message was stored: it expires in its time, and its sender is told when it waits long.
pub(super) fn accepted(core: &mut Core, message: &TerminalMessage) {
    track_expiry(core, message);
    track_queued(core, message);
}

/// Arms the escalation timer for a `queued` message that came from a pane (never for a note).
fn track_queued(core: &mut Core, message: &TerminalMessage) {
    if message.accepted.source.is_none() {
        return;
    }
    let id = &message.accepted.id;
    let notes = &mut core.tick_state_mut().terminal_messages;
    if notes.escalated.contains(id) {
        return;
    }
    let due_ms = message.accepted.accepted_ms.saturating_add(ESCALATE_MS);
    notes.waiting.insert(id.clone(), due_ms);
}

/// Updates escalation tracking and sends at most one note at the first of `needs_you`, `expired`,
/// `dismissed` or `closed`. Never writes a note about a note.
pub(super) fn on_state_changed(core: &mut Core, message: &TerminalMessage) {
    if matches!(
        message.state,
        StoreState::Queued | StoreState::NeedsYou | StoreState::Pasted
    ) {
        track_expiry(core, message);
    }
    if message.state == StoreState::Queued {
        track_queued(core, message);
        return;
    }
    let id = &message.accepted.id;
    let notes = &mut core.tick_state_mut().terminal_messages;
    notes.waiting.remove(id);
    if messages::is_final(message.state) {
        notes.escalated.remove(id);
    }
    let told = if message.state == StoreState::NeedsYou {
        !notes.needs_you.insert(id.clone())
    } else {
        messages::is_final(message.state) && notes.needs_you.remove(id)
    };
    if told {
        return;
    }
    let Some(source) = &message.accepted.source else {
        return;
    };
    let reason = match message.state {
        StoreState::NeedsYou => "may not have been delivered: the text may be in the input line",
        StoreState::Expired => "was not delivered: it expired",
        StoreState::Dismissed => "was not delivered: the person dismissed it",
        StoreState::Closed => "was not delivered: the pane closed",
        _ => return,
    };
    let label = peer::message_label(&message.accepted.message_id);
    let recipient = text_reduction::name(&message.accepted.recipient.name);
    let text = format!("{label} to {recipient} {reason}");
    deliver_note(core, source, text);
}

/// Tells the tick when the next message expires or its sender is told that it still waits.
pub(crate) fn dues(core: &Core, next: &mut Next, now: i64) {
    let notes = &core.tick_state().terminal_messages;
    for at in notes
        .waiting
        .values()
        .min()
        .into_iter()
        .chain(&notes.expires_ms)
    {
        next.at_ms(now, *at);
    }
}

/// Ends the messages that waited their time, and tells the apps and their senders.
fn expire(core: &mut Core) -> Result<()> {
    let now = core.now_ms();
    let due = |notes: &Notes| notes.expires_ms.is_some_and(|at| now >= at);
    if !due(&core.tick_state().terminal_messages) {
        return Ok(());
    }
    // One that fails is tried again after a while.
    core.tick_state_mut().terminal_messages.expires_ms = Some(now.saturating_add(ESCALATE_MS));
    let mut ended = Vec::new();
    StorePort::mutate(
        &mut core.store,
        "engine",
        &Uuid::new_v4().to_string(),
        "terminal_message.expire",
        |change| {
            ended = terminal_messages::expire_in(change, now.saturating_sub(TTL_MS), now)?;
            Ok((json!({}), Vec::new()))
        },
    )
    .map_err(errors::storage)?;
    messages::on_ended(core, &ended);
    let oldest = terminal_messages::next_to_expire(&core.store).map_err(errors::storage)?;
    let next = oldest.map(|accepted_ms| accepted_ms.saturating_add(TTL_MS));
    core.tick_state_mut().terminal_messages.expires_ms = next;
    Ok(())
}

/// Expires what waited its time and fires the escalation notes whose deadline has arrived.
pub(crate) fn advance(core: &mut Core) -> Result<()> {
    expire(core)?;
    let now = core.now_ms();
    let due: Vec<String> = core
        .tick_state()
        .terminal_messages
        .waiting
        .iter()
        .filter(|(_, due_ms)| now >= **due_ms)
        .map(|(id, _)| id.clone())
        .collect();
    for id in due {
        core.tick_state_mut().terminal_messages.waiting.remove(&id);
        let Some(message) = terminal_messages::by_id(&core.store, &id).map_err(errors::storage)?
        else {
            continue;
        };
        if message.state != StoreState::Queued {
            continue;
        }
        let Some(source) = &message.accepted.source else {
            continue;
        };
        if !core.tick_state_mut().terminal_messages.escalated.insert(id) {
            continue;
        }
        let ahead = messages::is_ahead(core, &message);
        let (_, reason) = messages::queued_arrival(core, &message, ahead);
        let reason_word = reason
            .as_ref()
            .map_or_else(|| "waiting".to_owned(), errors::wire_name);
        let label = peer::message_label(&message.accepted.message_id);
        let recipient = text_reduction::name(&message.accepted.recipient.name);
        let text = format!(
            "{label} to {recipient} is still queued after {}s: {reason_word}",
            limits::TERMINAL_ESCALATE_SEC
        );
        deliver_note(core, source, text);
    }
    Ok(())
}

/// Delivers an engine note to `source`: an automatic prompt for an agent pane, or a stored
/// message with `source: None` (header `[Soyeht → NAME · m:ID]`, no rate, no bound) for a
/// terminal pane.
fn deliver_note(core: &mut Core, source: &AgentMessageSource, text: String) {
    let Some(saved) = core
        .panes
        .get(&source.pane_id)
        .filter(|pane| !pane.stored.closed && pane.stored.pane.state != PaneState::Dead)
        .map(|pane| pane.stored.clone())
    else {
        return;
    };
    let result = match saved.pane.mode {
        PaneMode::Agent => deliver_to_agent(core, saved, text),
        PaneMode::Terminal => deliver_to_terminal(core, &saved.pane, text),
        _ => Ok(()),
    };
    errors::log_if_failed("engine.terminal_message_note_failed", result);
}

fn deliver_to_agent(core: &mut Core, saved: crate::model::StoredPane, text: String) -> Result<()> {
    let pane_id = saved.pane.pane_id.clone();
    let mut state = core.agent_state(&pane_id)?;
    if state.harness_switch.is_some() {
        return Ok(());
    }
    state.enqueue(text, PromptOrigin::Automatic, core.timestamp())?;
    let mut changes = Changes::default();
    changes
        .events
        .push(methods::queued(&pane_id, &state, core.now_ms(), None)?);
    core.commit_agent(saved, state, changes, None, json!({}))?;
    Ok(())
}

fn deliver_to_terminal(
    core: &mut Core,
    target: &soyeht_protocol::Pane,
    text: String,
) -> Result<()> {
    if !receives(target) {
        return Ok(());
    }
    let now_ms = core.now_ms();
    let recipient = core.peer_source(target)?;
    let ahead = terminal_messages::queue_heads(&core.store, &target.pane_id)
        .map_err(errors::storage)?
        .iter()
        .any(|head| head.accepted.recipient.harness == recipient.harness)
        || inbox::is_in_flight(core, &target.pane_id);
    let (delivery, reason) = arrival(core, target, ahead);
    let (id, message_id) = peer::fresh_ids(|id| {
        terminal_messages::has_message_id(&core.store, id).map_err(errors::storage)
    })?;
    let note = NewTerminalMessage {
        id: id.clone(),
        message_id,
        recipient,
        source: None,
        idempotency_key: None,
        text,
        accepted_ms: now_ms,
        delivery,
    };
    let (mut dropped, mut admitted) = (Vec::new(), false);
    StorePort::mutate(
        &mut core.store,
        "engine",
        &Uuid::new_v4().to_string(),
        "terminal_message.note",
        |change| {
            (dropped, admitted) = terminal_messages::trim_notes_in(
                change,
                &target.pane_id,
                limits::TERMINAL_MESSAGES_PER_SENDER,
                now_ms,
            )?;
            if admitted {
                terminal_messages::accept_in(change, &note, reason.as_ref())?;
            }
            Ok((json!({}), Vec::new()))
        },
    )
    .map_err(errors::storage)?;
    messages::on_ended(core, &dropped);
    if admitted {
        messages::on_accepted(core, &id);
        inbox::message_accepted(core, &target.pane_id);
    }
    Ok(())
}
