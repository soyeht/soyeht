//! The messages for the harness of a terminal pane: which pane takes one, what is stored, and
//! when the engine starts typing it.
//!
//! A message is stored in the transaction that answers its sender, in the order the engine accepts
//! them under the Core lock, and it survives a restart. For a harness Soyeht started whose turns
//! are told, the engine types it through `rendered_view::say` when the harness waits at its prompt.

use crate::{
    agents::{message_rate, peer},
    core::Core,
    errors::{self, Result},
    model, rendered_view, terminal_harness, text_reduction,
};
use serde_json::Value;
use soyeht_protocol::{
    AgentMessageDelivery, AgentMessageParams, AgentMessageReason, AgentMessageResult,
    AgentMessageSource, Pane, PaneMode, client_policy, limits,
};
use soyeht_store::{agents, terminal_messages};

/// Why a message to a terminal pane with no known harness in its foreground is refused.
const NO_HARNESS_REASON: &str =
    "This terminal pane runs no harness Soyeht knows, so it cannot receive messages";

/// Why a message to a terminal pane whose harness is known and is no recipient is refused.
const NO_RECIPIENT_REASON: &str = "The harness in this terminal pane cannot receive messages";

/// What one terminal input keeps for the engine around the sender's words: the header and the
/// line that says how to reply, with three names of the longest length, the marks of a paste and
/// the Enter.
const RESERVED_BYTES: usize = 1024;

/// The longest text of a message to a terminal pane: what one terminal input takes with it.
const TEXT_BYTES: usize = client_policy::TERMINAL_INPUT_CHUNK_BYTES - RESERVED_BYTES;

/// How long a message waits, in milliseconds.
const TTL_MS: i64 = limits::TERMINAL_MESSAGE_TTL_SEC as i64 * 1000;

/// Whether `pane` is a terminal pane whose foreground program is a harness that takes messages:
/// each one the engine knows but Gemini CLI (contract 29, section 2).
pub(crate) fn receives(pane: &Pane) -> bool {
    let harness = pane.terminal_harness.as_ref();
    pane.mode == PaneMode::Terminal
        && harness.is_some_and(|harness| harness.id != terminal_harness::GEMINI_HARNESS_ID)
}

/// Why the terminal pane `pane`, which does not [`receives`], takes no message.
pub(crate) fn refusal(pane: &Pane) -> &'static str {
    match pane.terminal_harness {
        Some(_) => NO_RECIPIENT_REASON,
        None => NO_HARNESS_REASON,
    }
}

/// Why the engine cannot type into the harness of `pane` safely, so that a message is the person's
/// to paste, or none when something tells it whether the harness waits.
pub(crate) fn held(core: &Core, pane: &Pane) -> Option<AgentMessageReason> {
    // What a harness reports of itself is not used here yet: the other reasons to hold a message
    // for it (contract 29, H5) have no table, and without them it would wait for a prompt nobody
    // knows how to see.
    held_for(terminal_harness::started(core, pane), false)
}

/// [`held`] for the harness Soyeht `started`, or for one the person started (none). `reports` is
/// whether one the person started tells its state now, in a pane whose supervisor can guard what
/// is typed into a shell: its messages then wait like any other. What else keeps the engine from
/// typing into such a harness is not known here yet, and comes after that in the order of reasons.
fn held_for(started: Option<&str>, reports: bool) -> Option<AgentMessageReason> {
    match started {
        None => (!reports).then_some(AgentMessageReason::ByHand),
        Some(harness) => {
            (!terminal_harness::tells_turns(harness)).then_some(AgentMessageReason::Unverified)
        }
    }
}

/// What the sender of a new message to `pane` is told of it: `typing_now` when the harness waits
/// at its prompt and nothing is ahead, `held` when the engine cannot type safely, else `waiting`.
fn arrival(
    core: &Core,
    pane: &Pane,
    ahead: bool,
) -> (AgentMessageDelivery, Option<AgentMessageReason>) {
    if let Some(reason) = held(core, pane) {
        return (AgentMessageDelivery::Held, Some(reason));
    }
    if ahead {
        return (
            AgentMessageDelivery::Waiting,
            Some(AgentMessageReason::Behind),
        );
    }
    if rendered_view::holds_question(core, &pane.pane_id) {
        return (
            AgentMessageDelivery::Waiting,
            Some(AgentMessageReason::Question),
        );
    }
    if rendered_view::waits_at_prompt(core, &pane.pane_id) {
        return (AgentMessageDelivery::TypingNow, None);
    }
    (
        AgentMessageDelivery::Waiting,
        Some(AgentMessageReason::Busy),
    )
}

/// Who sent the terminal pane `pane` the message `id`, as its harness may write it, while the
/// engine keeps that message, whatever became of it.
pub(crate) fn sender_of(core: &Core, pane: &Pane, id: &str) -> Result<Option<AgentMessageSource>> {
    let Some(id) = peer::parse_message_id(id) else {
        return Ok(None);
    };
    let received = terminal_messages::received(&core.store, &pane.pane_id, &id);
    Ok(received
        .map_err(errors::storage)?
        .and_then(|message| message.accepted.source))
}

/// Whether the pane a message is for may be a terminal, by its id or its name: what the terminals
/// run then decides who takes it, so it is read first.
pub(crate) fn may_address(core: &Core, sender: &Pane, params: &AgentMessageParams) -> bool {
    let name = params.target_name.as_deref().map(text_reduction::folded);
    core.open_panes_of(sender)
        .filter(|pane| pane.mode == PaneMode::Terminal)
        .any(|pane| {
            params.target_pane_id.as_ref() == Some(&pane.pane_id)
                || name
                    .as_ref()
                    .is_some_and(|name| *name == text_reduction::folded(&pane.name))
        })
}

/// Stores the message of `request` (the connection, the method and its parameters) from `sender`
/// for the harness of the terminal pane `target`, last in the pane's queue.
///
/// The recipient's mode is not asked: what the harness does with a prompt is for its own
/// approval prompts to decide, as for anything the person pastes.
pub(crate) fn accept(
    core: &mut Core,
    request: (&str, &str, &Value),
    sender: &Pane,
    target: &Pane,
) -> Result<Value> {
    let (connection, method, params) = request;
    let text = peer::message_text(params)?;
    let key = errors::param_str(params, "idempotencyKey")?;
    let sent = terminal_messages::sent(&core.store, &sender.pane_id, key);
    if let Some(sent) = sent.map_err(errors::storage)? {
        // The request was answered, and the receipt of it is gone before the message.
        let accepted = &sent.accepted;
        if accepted.recipient.pane_id != target.pane_id || accepted.text != text {
            return Err(errors::idempotency_conflict(
                "Idempotency key belongs to another message",
            ));
        }
        return answer(accepted, sent.reason.clone());
    }
    let window = message_rate::admit_message(core, &sender.pane_id, &target.pane_id)?;
    if text.len() > TEXT_BYTES {
        return Err(errors::invalid(format!(
            "A message to a terminal pane is at most {TEXT_BYTES} bytes and this one is {}: write \
             it to a file and send the path",
            text.len()
        )));
    }
    let expired_ms = window.now_ms.saturating_sub(TTL_MS);
    let open =
        terminal_messages::open_of(&core.store, &target.pane_id, &sender.pane_id, expired_ms)
            .map_err(errors::storage)?;
    admit(&open, &target.name)?;
    let (delivery, reason) = arrival(core, target, open.ahead);
    let (id, message_id) = peer::fresh_ids(|id| {
        terminal_messages::has_message_id(&core.store, id).map_err(errors::storage)
    })?;
    let message = terminal_messages::NewTerminalMessage {
        id,
        message_id,
        recipient: core.peer_source(target)?,
        source: Some(core.peer_source(sender)?),
        idempotency_key: Some(key.to_owned()),
        text,
        accepted_ms: window.now_ms,
        delivery,
    };
    let result = answer(&message, reason.clone())?;
    let stored = core.mutate(connection, method, params, |change| {
        terminal_messages::expire_in(change, expired_ms, window.now_ms)?;
        terminal_messages::accept_in(change, &message, reason.as_ref())?;
        agents::record_message(
            change,
            &sender.pane_id,
            &target.pane_id,
            window.now_ms,
            window.since_ms,
        )?;
        Ok((result, Vec::new()))
    })?;
    rendered_view::message_accepted(core, &target.pane_id);
    Ok(stored.result)
}

/// Refuses one message more than a pane, or one sender of it, may have open.
fn admit(open: &terminal_messages::OpenMessages, recipient: &str) -> Result<()> {
    let recipient = text_reduction::name(recipient);
    if open.total >= limits::TERMINAL_MESSAGES_PENDING {
        return Err(errors::pane_busy(format!(
            "{} messages already wait for {recipient}",
            open.total
        )));
    }
    if open.from_sender >= limits::TERMINAL_MESSAGES_PER_SENDER {
        return Err(errors::pane_busy(format!(
            "{} of your messages already wait for {recipient}",
            open.from_sender
        )));
    }
    Ok(())
}

/// What `agent.message` answers for a stored message.
fn answer(
    message: &terminal_messages::NewTerminalMessage,
    reason: Option<AgentMessageReason>,
) -> Result<Value> {
    model::to_value(&AgentMessageResult {
        prompt_id: message.id.clone(),
        queued: true,
        message_id: Some(peer::message_label(&message.message_id)),
        delivery: Some(message.delivery.clone()),
        reason,
    })
}

#[cfg(test)]
mod tests;
