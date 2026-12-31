//! `pane.message.paste`: the person has a stored message pasted, framed as the engine types it and
//! with no Enter, into a harness that the engine may not type into by itself (contract 29, R18).

use super::{
    by_hand, commit_typing, is_being_written, is_for_front, record, revert_to_queued, told_by_hooks,
};
use crate::{
    agents::peer,
    core::Core,
    dispatch::Outcome,
    errors::{self, Result},
    input::Reached,
    model::{self, TerminalInstance},
    offload::Offload,
    pane_size,
    rendered_view::{
        look::{self, Seen},
        say::{SCREEN_TIMEOUT, sight_for},
    },
    terminal_inbox,
    terminal_status::{self, LiveReport},
};
use serde_json::Value;
use soyeht_protocol::{
    PaneMessagePasteParams, PaneMessagePasteResult, PaneState, PaneViewSayResult,
    TerminalMessageState as Shown, rendered_input,
};
use soyeht_store::terminal_messages::{self, TerminalMessage, TerminalMessageState as State};
use soyeht_transcript::ShownPrompt;

/// Pastes the queued message that `params` names. A repeat of a request whose answer was lost finds
/// the message `pasted`, and is told so: it goes in once.
pub(crate) fn paste(core: &mut Core, connection: &str, params: &Value) -> Result<Outcome> {
    let asked: PaneMessagePasteParams = model::typed_params(params)?;
    check_pane(core, &asked.pane_id)?;
    let unknown = || errors::not_found("Message not found");
    let short_id = peer::parse_message_id(&asked.message_id).ok_or_else(unknown)?;
    let message = terminal_messages::received(&core.store, &asked.pane_id, &short_id)
        .map_err(errors::storage)?
        .ok_or_else(unknown)?;
    match message.state {
        State::Queued => {}
        State::Pasted => {
            let whole = framed(core, &message)?.len();
            return told(&message, whole, true).map(Outcome::Reply);
        }
        _ => return Err(not_queued()),
    }
    check_recipient(core, &message)?;
    pane_size::computer_acted(core, connection, &asked.pane_id);
    if told_by_hooks(core, &asked.pane_id) {
        return write_unless_asked(core, message, None);
    }
    let no_harness = || errors::terminal_only("No harness has the foreground of this terminal");
    let scan = by_hand::scan(core, &asked.pane_id).ok_or_else(no_harness)?;
    let pane_id = asked.pane_id.clone();
    Ok(by_hand::with_front(&pane_id, scan, move |core, front| {
        let front = front.ok_or_else(no_harness)?;
        check_recipient(core, &message)?;
        write_unless_asked(core, message, Some(front.pid))
    }))
}

/// Writes the message into the harness (`front` in a shell), unless it reports a question and its
/// screen shows a dialog, or cannot be read to say: any program can print the report, so it
/// refuses nothing alone (contract 29, H5).
fn write_unless_asked(
    core: &mut Core,
    message: TerminalMessage,
    front: Option<u32>,
) -> Result<Outcome> {
    let pane_id = message.accepted.recipient.pane_id.clone();
    let sight = terminal_status::live_report(core, &pane_id)
        .filter(|report| report.state == LiveReport::Blocked)
        .and_then(|_| core.panes[&pane_id].stored.pane.terminal_harness.as_ref())
        .and_then(|harness| sight_for(core, &pane_id, &harness.id));
    let Some((at, sight)) = sight else {
        return write(core, message, front);
    };
    Ok(Outcome::Offload(Offload::new(
        SCREEN_TIMEOUT,
        look::ANSWER_DEADLINE,
        move || Ok(sight.read(ShownPrompt::asks)),
        move |core, seen| {
            check_recipient(core, &message)?;
            match seen? {
                Seen::Shown => Err(waits_on_a_question()),
                Seen::NotShown if look::now_at(core, &pane_id) == Some(at) => {
                    write(core, message, front)
                }
                _ => Err(errors::harness_busy(
                    "The harness may wait on a question: its screen could not be read",
                )),
            }
        },
    )))
}

fn waits_on_a_question() -> errors::Error {
    errors::harness_busy("The harness waits on a question")
}

/// Why `message` may not be pasted now: its pane takes nothing, or runs another harness than the
/// one it was sent to (contract 29, H5).
fn check_recipient(core: &Core, message: &TerminalMessage) -> Result<()> {
    check_pane(core, &message.accepted.recipient.pane_id)?;
    if is_for_front(core, message) {
        return Ok(());
    }
    Err(errors::terminal_only(
        "Another harness than the one it was sent to runs in this terminal",
    ))
}

/// Why nothing may be pasted into `pane_id` now.
fn check_pane(core: &Core, pane_id: &str) -> Result<()> {
    let pane = crate::rendered_view::terminal_pane(core, pane_id)?;
    if pane.state == PaneState::Dead || !terminal_inbox::receives(pane) {
        return Err(errors::terminal_only(
            "No harness that takes messages runs in this terminal",
        ));
    }
    if core.rendered_views().prompts.contains_key(pane_id) {
        return Err(waits_on_a_question());
    }
    // It would go in behind the other, whose Enter would then be withheld.
    if is_being_written(core, pane_id) {
        return Err(errors::harness_busy(
            "Another message is being typed into this terminal",
        ));
    }
    Ok(())
}

fn not_queued() -> errors::Error {
    errors::stale_reference("The message is not waiting any more")
}

fn framed(core: &Core, message: &TerminalMessage) -> Result<String> {
    rendered_input::paste(&terminal_inbox::typed_text(core, message))
        .ok_or_else(|| errors::invalid("There is no message to paste"))
}

/// Writes the message, whose `typing` is committed before any byte is. In a shell pane the write
/// names the process that must still be in front, where the supervisor can check it (ADR 0205).
fn write(core: &mut Core, message: TerminalMessage, front: Option<u32>) -> Result<Outcome> {
    let text = framed(core, &message)?;
    let id = message.accepted.id.clone();
    let pane_id = message.accepted.recipient.pane_id.clone();
    let guards = core.supervisor()?.guards_input();
    let terminal = super::instance_of(core, &pane_id);
    let begun = core.begin_stored_message(
        &pane_id,
        &text,
        front.filter(|_| guards),
        |core, input_key| commit_typing(core, &id, input_key),
    )?;
    let written = begun.ok_or_else(not_queued)?.type_then_check(
        text.into_bytes(),
        "",
        [Box::new(|| {}), Box::new(|| {})],
        move |core, reached| match reached {
            Reached::Nothing => revert_to_queued(core, &pane_id, &id),
            Reached::Part => {
                super::super::set_left(core, &pane_id, terminal.as_ref());
                record(core, &id, State::Typing, State::NeedsYou);
                Ok(())
            }
            Reached::Whole => {
                super::super::set_left(core, &pane_id, terminal.as_ref());
                record(core, &id, State::Typing, State::Pasted);
                Ok(())
            }
        },
        |core, pasted| pasted.leave(core),
    );
    written.map_reply(move |said| {
        let said: PaneViewSayResult = model::typed_params(&said)?;
        let accepted = usize::try_from(said.accepted_bytes).unwrap_or(usize::MAX);
        told(&message, accepted, said.complete)
    })
}

fn told(message: &TerminalMessage, accepted: usize, complete: bool) -> Result<Value> {
    model::to_value(&PaneMessagePasteResult {
        message_id: peer::message_label(&message.accepted.message_id),
        state: match (complete, accepted) {
            (true, _) => Shown::Pasted,
            (false, 0) => Shown::Queued,
            (false, _) => Shown::NeedsYou,
        },
        accepted_bytes: u32::try_from(accepted).unwrap_or(u32::MAX),
        complete,
    })
}

/// A prompt was submitted in a harness that tells its turns: the message pasted first into its
/// input line is `delivered`.
pub(super) fn sent(core: &mut Core, terminal: &TerminalInstance) {
    if told_by_hooks(core, &terminal.pane_id) {
        taken(core, &terminal.pane_id, State::Delivered);
    }
}

/// The harness of `pane_id` took what its input line held: the message pasted first ends as `end`.
pub(super) fn taken(core: &mut Core, pane_id: &str, end: State) {
    if !core.rendered_views().inbox.open.contains_key(pane_id) {
        return;
    }
    match terminal_messages::oldest_pasted(&core.store, pane_id).map_err(errors::storage) {
        Ok(Some(message)) => {
            record(core, &message.accepted.id, State::Pasted, end);
        }
        Ok(None) => {}
        Err(error) => errors::log_if_failed("engine.terminal_message_read_failed", Err(error)),
    }
}
