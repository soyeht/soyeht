//! The messages for the harness of a terminal pane: which pane takes one, what is stored, and
//! when the engine starts typing it.
//!
//! A message is stored in the transaction that answers its sender, in the order the engine accepts
//! them under the Core lock, and it survives a restart. For a harness Soyeht started whose turns
//! are told, the engine types it through `rendered_view::say` when the harness waits at its prompt.

mod messages;
mod notes;

pub(crate) use messages::{on_ended, on_restart, on_state_changed, reason_changed, snapshot_panes};
pub(crate) use notes::{Notes, advance, dues};

use crate::{
    agents::{hooks, message_rate, peer},
    core::Core,
    dispatch::Outcome,
    errors::{self, Result},
    model, rendered_view,
    terminal_foreground::{self, System},
    terminal_harness,
    terminal_status::{self, LiveReport},
    text_reduction,
};
use serde_json::Value;
use soyeht_platform::log;
use soyeht_protocol::{
    AgentMessageDelivery, AgentMessageParams, AgentMessageReason, AgentMessageResult,
    AgentMessageSource, Pane, PaneMode, client_policy, limits, method, rendered_input,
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

/// The longest paste typed into a harness the person started, its marks and header included: what a
/// terminal of macOS takes in one write, so that no part of it is left for the shell (contract 29,
/// H9).
pub(crate) const HAND_STARTED_PASTE_BYTES: usize = 1022;

/// How long a message waits, in milliseconds.
const TTL_MS: i64 = limits::TERMINAL_MESSAGE_TTL_SEC as i64 * 1000;

/// Whether `method` pastes, dismisses or tells of a message stored for a terminal pane.
pub(crate) fn handles(method: &str) -> bool {
    matches!(
        method,
        method::PANE_MESSAGE_PASTE | method::PANE_MESSAGE_DISMISS | method::AGENT_MESSAGE_STATUS
    )
}

/// Answers a request that [`handles`] names.
pub(crate) fn request(core: &mut Core, asked: (&str, &str, &Value)) -> Result<Outcome> {
    let (connection, method, params) = asked;
    match method {
        method::PANE_MESSAGE_PASTE => rendered_view::inbox::paste(core, connection, params),
        method::PANE_MESSAGE_DISMISS => {
            messages::dismiss(core, connection, params).map(Outcome::Reply)
        }
        _ => messages::status(core, connection, params).map(Outcome::Reply),
    }
}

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
/// to paste, or none when something tells it whether the harness waits (contract 29, H5).
pub(crate) fn held(core: &Core, pane: &Pane) -> Option<AgentMessageReason> {
    match terminal_harness::started(core, pane) {
        Some(harness) if terminal_harness::tells_turns(harness) => None,
        // The harness is the pane's own process, so no shell is left to run a paste when it ends.
        Some(_) => held_by_reports(core, pane, true).map(|_| AgentMessageReason::Unverified),
        None => held_by_reports(core, pane, false),
    }
}

/// The `held` rows of contract 29, H5, in their order, for a harness known only by its reports.
/// `no_shell` says that none is behind it.
fn held_by_reports(core: &Core, pane: &Pane, no_shell: bool) -> Option<AgentMessageReason> {
    if !core.supervisor().is_ok_and(|link| link.guards_input()) {
        return Some(AgentMessageReason::ByHand);
    }
    let Some(reported) = terminal_status::live_report(core, &pane.pane_id) else {
        return Some(AgentMessageReason::ByHand);
    };
    let Some(harness) = pane.terminal_harness.as_ref() else {
        return Some(AgentMessageReason::ByHand);
    };
    let prompt = soyeht_transcript::prompt(&harness.id);
    if !prompt.is_some_and(|prompt| prompt.bracketed_paste) {
        return Some(AgentMessageReason::NoPaste);
    }
    if !prompt.is_some_and(|prompt| prompt.shown.is_some())
        || !terminal_foreground::hand_started_enabled(&harness.id, System::CURRENT)
    {
        return Some(AgentMessageReason::Unverified);
    }
    // The versions of H10 were read on Linux and macOS.
    let shell_keeps_a_paste = !cfg!(windows)
        && !reported.through_shell
        && terminal_foreground::shell_verified(core, &pane.pane_id);
    if !no_shell && !shell_keeps_a_paste {
        return Some(AgentMessageReason::Unverified);
    }
    None
}

/// What the sender of a new message to `pane` is told of it (contract 29, W1 and H5).
pub(crate) fn arrival(
    core: &Core,
    pane: &Pane,
    ahead: bool,
) -> (AgentMessageDelivery, Option<AgentMessageReason>) {
    if pane.terminal_harness.is_none() {
        return (
            AgentMessageDelivery::Waiting,
            Some(AgentMessageReason::NotRunning),
        );
    }
    if let Some(reason) = held(core, pane) {
        return (AgentMessageDelivery::Held, Some(reason));
    }
    if ahead {
        return (
            AgentMessageDelivery::Waiting,
            Some(AgentMessageReason::Behind),
        );
    }
    if terminal_harness::told_by_hooks(core, pane) {
        if rendered_view::holds_question(core, &pane.pane_id) {
            return (
                AgentMessageDelivery::Waiting,
                Some(AgentMessageReason::Question),
            );
        }
        if rendered_view::waits_at_prompt(core, &pane.pane_id) {
            return (AgentMessageDelivery::TypingNow, None);
        }
        return (
            AgentMessageDelivery::Waiting,
            Some(AgentMessageReason::Busy),
        );
    }
    arrival_by_reports(core, pane)
}

/// The non-held rows of H5 for a harness known by its reports, after `held` and `behind`.
fn arrival_by_reports(
    core: &Core,
    pane: &Pane,
) -> (AgentMessageDelivery, Option<AgentMessageReason>) {
    let Some(reported) = terminal_status::live_report(core, &pane.pane_id) else {
        return (AgentMessageDelivery::Held, Some(AgentMessageReason::ByHand));
    };
    if reported.state == LiveReport::Blocked || rendered_view::holds_question(core, &pane.pane_id) {
        return (
            AgentMessageDelivery::Waiting,
            Some(AgentMessageReason::Question),
        );
    }
    if matches!(reported.state, LiveReport::Working | LiveReport::Error) {
        return (
            AgentMessageDelivery::Waiting,
            Some(AgentMessageReason::Busy),
        );
    }
    if terminal_status::input_since_report(core, &pane.pane_id) {
        return (
            AgentMessageDelivery::Waiting,
            Some(AgentMessageReason::Draft),
        );
    }
    (AgentMessageDelivery::TypingNow, None)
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
    let (from, to) = (core.peer_source(sender)?, core.peer_source(target)?);
    let expired_ms = window.now_ms.saturating_sub(TTL_MS);
    let open = terminal_messages::open_of(
        &core.store,
        &target.pane_id,
        &sender.pane_id,
        expired_ms,
        &to.harness,
    )
    .map_err(errors::storage)?;
    admit(&open, &target.name)?;
    let (delivery, reason) = arrival(core, target, open.ahead);
    let (id, message_id) = peer::fresh_ids(|id| {
        terminal_messages::has_message_id(&core.store, id).map_err(errors::storage)
    })?;
    if !terminal_harness::started(core, target).is_some_and(terminal_harness::tells_turns) {
        let header = peer::header(&from.name, &to.name, &message_id);
        admit_by_hand(&(header + &answer_line(core, target, &message_id)), &text)?;
    }
    let message = terminal_messages::NewTerminalMessage {
        id,
        message_id,
        recipient: to,
        source: Some(from),
        idempotency_key: Some(key.to_owned()),
        text,
        accepted_ms: window.now_ms,
        delivery,
    };
    let result = answer(&message, reason.clone())?;
    let mut expired = Vec::new();
    let stored = core.mutate(connection, method, params, |change| {
        expired = terminal_messages::expire_in(change, expired_ms, window.now_ms)?;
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
    messages::on_ended(core, &expired);
    if !stored.repeated {
        messages::on_accepted(core, &message.id);
    }
    rendered_view::inbox::message_accepted(core, &target.pane_id);
    Ok(stored.result)
}

/// The text of `message` as its harness gets it: the header, the line that says how to answer where
/// there is one, and the words.
pub(crate) fn typed_text(core: &Core, message: &terminal_messages::TerminalMessage) -> String {
    let accepted = &message.accepted;
    let (to, id) = (&accepted.recipient, &accepted.message_id);
    let from = accepted.source.as_ref();
    let header = peer::header(from.map_or("Soyeht", |from| &from.name), &to.name, id);
    // Nobody reads an answer to a note of the engine's own.
    let answer = from
        .and_then(|_| core.panes.get(&to.pane_id))
        .map(|running| answer_line(core, &running.stored.pane, id))
        .unwrap_or_default();
    header + &answer + &accepted.text
}

/// The line under the header that tells a harness with no message tools how to answer the message
/// `id`, or nothing: one that has them is told by them, and another was not seen to do it.
fn answer_line(core: &Core, pane: &Pane, id: &str) -> String {
    let by_hand = terminal_harness::started(core, pane).is_none();
    let harness = pane.terminal_harness.as_ref();
    if !harness.is_some_and(|harness| terminal_harness::answers_by_command(&harness.id, by_hand)) {
        return String::new();
    }
    match hooks::answer_line(&core.directory, &peer::message_label(id)) {
        Ok(line) => format!("{} {line} '...')\n", peer::ANSWER_OPEN),
        Err(error) => {
            log::failure("engine.answer_line_failed", &error);
            String::new()
        }
    }
}

/// Refuses a text whose paste is longer than what is typed into a harness that is known only by its
/// reports: one the person started, or one Soyeht started with no hooks.
fn admit_by_hand(header: &str, text: &str) -> Result<()> {
    let marks = rendered_input::paste("x").map_or(0, |paste| paste.len() - 1);
    let most = HAND_STARTED_PASTE_BYTES.saturating_sub(marks + header.len());
    if text.len() <= most {
        return Ok(());
    }
    Err(errors::invalid(format!(
        "A message to this harness is at most {most} bytes and this one is {}: write it to a file \
         and send the path",
        text.len()
    )))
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
mod messages_tests;
#[cfg(test)]
mod tests;
