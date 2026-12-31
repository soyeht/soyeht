//! Typing stored terminal messages (`terminal_messages`) through the same screen-checked machine
//! as `pane.view.say`, with no request behind them (contract 29, R11 to R22).

use super::{
    DeliveryMode, Stored, current, gates, look_for_rest, rested, sight, sight_for, start_stored,
};
use crate::{
    core::Core,
    dispatch::Outcome,
    errors::{self, Result},
    model::TerminalInstance,
    pane_binding::require_current,
    ports::StorePort,
    rendered_view::look::{self, At, Seen},
    terminal_harness, terminal_inbox, terminal_redraw, terminal_status,
    tick_due::{Next, within_ms},
};
use serde_json::json;
use soyeht_protocol::PaneState;
use soyeht_store::terminal_messages::{
    self, StateChange, TerminalMessage, TerminalMessageState as State,
};
use std::collections::{BTreeMap, BTreeSet};
use uuid::Uuid;

pub(super) mod by_hand;
mod paste;

pub(crate) use {
    by_hand::{harness_matches, passed, reported},
    paste::paste,
};

/// How long a pane with a waiting message must receive no input before the engine looks for an
/// empty prompt (contract 29, R16).
pub(super) const TERMINAL_QUIET_MS: i64 = 2_000;
/// How long after the Enter the engine waits for confirmation (contract 29, R21 and H4).
const TERMINAL_CONFIRM_MS: i64 = 8_000;
/// How long until a screen that did not change is looked at again: what kept the last attempt from
/// typing may not have been on it (a look that ran out of time, a supervisor that was away).
const SAME_SCREEN_MS: i64 = 30_000;

/// What the engine keeps in memory of stored terminal messages being typed, confirmed or waited
/// on: with nothing here, nothing is read from the database or looked at.
#[derive(Default)]
pub(in crate::rendered_view) struct Inbox {
    /// Panes with a message that has not ended, and the process it is for.
    open: BTreeMap<String, TerminalInstance>,
    /// Those of them with a `queued` message.
    waiting: BTreeSet<String>,
    /// Panes currently running the look-paste-enter machine.
    typing: BTreeMap<String, Run>,
    /// Panes with a `typed` message waiting for confirmation or its timeout.
    typed: BTreeMap<String, Typed>,
    /// The screen a quiet look last read, and when: the same one is read again after
    /// `SAME_SCREEN_MS`, and one that changed after `TERMINAL_QUIET_MS`.
    quiet_looked: BTreeMap<String, (At, i64)>,
    /// When non-passive input last reached each pane (for hand-started quiet checks).
    last_input_ms: BTreeMap<String, i64>,
    /// Count of non-passive inputs to each pane (for hand-started H3 checks).
    inputs: BTreeMap<String, u64>,
    /// `terminal_status` counter when the last hand-started Enter was written (H2.2, H4).
    entered_report_at: BTreeMap<String, u64>,
    /// Hand-started `needs_you` messages that a first `working` report with no input between
    /// still turns into `unconfirmed` (H4).
    late_confirm: BTreeMap<String, LateConfirm>,
    /// The panes whose hand-started harness reported `working` and has not rested since.
    in_turn: BTreeSet<String>,
    /// Distinguishes consecutive background steps of the same pane's typing run.
    step: u64,
}

/// One message on its way through the look-paste-enter machine.
struct Run {
    id: String,
    terminal: TerminalInstance,
    /// The store says `typing`, and nothing yet of how it ended.
    typing: bool,
    /// A prompt hook (`ByHooks`) or a `working` report (`ByHand`) came before the end of the
    /// write was applied here.
    confirmed: bool,
    /// For a hand-started harness, the foreground pid once read for this attempt.
    by_hand_pid: Option<u32>,
}

enum Confirm {
    Hook,
    Working { pid: u32 },
}

struct Typed {
    id: String,
    terminal: TerminalInstance,
    confirm: Confirm,
    since_ms: i64,
}

struct LateConfirm {
    id: String,
    pid: u32,
}

pub(super) fn instance_of(core: &Core, pane_id: &str) -> Option<TerminalInstance> {
    let running = core.panes.get(pane_id)?;
    let stored = &running.stored;
    (!stored.closed && stored.pane.state != PaneState::Dead).then(|| TerminalInstance {
        pane_id: pane_id.to_owned(),
        instance_key: stored.instance_key.clone(),
        generation: stored.pane.generation,
    })
}

fn is_alive(core: &Core, terminal: &TerminalInstance) -> bool {
    require_current(&core.panes, terminal).is_ok()
        && core
            .panes
            .get(&terminal.pane_id)
            .is_some_and(|running| running.stored.pane.state != PaneState::Dead)
}

fn commit_state(core: &mut Core, id: &str, step: &StateChange<'_>) -> Result<bool> {
    let mut changed = false;
    StorePort::mutate(
        &mut core.store,
        "engine",
        &Uuid::new_v4().to_string(),
        "terminal_message.state",
        |change| {
            changed = terminal_messages::set_state_in(change, id, step)?;
            Ok((json!({}), Vec::new()))
        },
    )
    .map_err(errors::storage)?;
    if changed {
        terminal_inbox::on_state_changed(core, id);
    }
    Ok(changed)
}

fn open_panes_logged(core: &Core) -> Option<Vec<(String, bool)>> {
    match terminal_messages::open_panes(&core.store).map_err(errors::storage) {
        Ok(panes) => Some(panes),
        Err(error) => {
            errors::log_if_failed("engine.terminal_message_restart_failed", Err(error));
            None
        }
    }
}

/// Reconciles messages left in flight across an engine restart and loads waiting panes once.
pub(crate) fn reconcile_on_restart(core: &mut Core) {
    // What the senders were told is read first, and the messages of a pane that is gone end before
    // the others are recovered: each of those has one note, that the pane closed.
    terminal_inbox::on_restart(core);
    if let Some(panes) = open_panes_logged(core) {
        for (pane_id, _) in panes {
            if instance_of(core, &pane_id).is_none() {
                close_pane(core, &pane_id);
            }
        }
    }
    let now = core.now_ms();
    let mut needs_you = Vec::new();
    let recovered = StorePort::mutate(
        &mut core.store,
        "engine",
        &Uuid::new_v4().to_string(),
        "terminal_message.restart",
        |change| {
            needs_you = terminal_messages::recover_on_restart_in(change, now)?;
            Ok((json!({}), Vec::new()))
        },
    )
    .map_err(errors::storage);
    errors::log_if_failed(
        "engine.terminal_message_restart_failed",
        recovered.map(drop),
    );
    terminal_inbox::on_ended(core, &needs_you);
    let Some(panes) = open_panes_logged(core) else {
        return;
    };
    for (pane_id, queued) in panes {
        if let Some(terminal) = instance_of(core, &pane_id) {
            let inbox = &mut core.rendered_views_mut().inbox;
            if queued {
                inbox.waiting.insert(pane_id.clone());
            }
            inbox.open.insert(pane_id, terminal);
        }
    }
}

/// Notes that a new message was accepted for `pane_id` and types it at once if the harness waits.
pub(crate) fn message_accepted(core: &mut Core, pane_id: &str) {
    let Some(terminal) = instance_of(core, pane_id) else {
        return close_pane(core, pane_id);
    };
    let inbox = &mut core.rendered_views_mut().inbox;
    inbox.open.insert(pane_id.to_owned(), terminal);
    inbox.waiting.insert(pane_id.to_owned());
    try_type(core, pane_id);
}

/// Whether `pane_id` has a queued message waiting to be typed, for whatever harness.
pub(crate) fn has_waiting(core: &Core, pane_id: &str) -> bool {
    core.rendered_views().inbox.waiting.contains(pane_id)
}

/// Whether any pane has an open or pasted message.
pub(crate) fn has_open(core: &Core) -> bool {
    !core.rendered_views().inbox.open.is_empty()
}

/// Whether a message is being typed into `pane_id`, or its confirmation is waited for.
pub(crate) fn is_in_flight(core: &Core, pane_id: &str) -> bool {
    let inbox = &core.rendered_views().inbox;
    inbox.typing.contains_key(pane_id)
        || inbox.typed.contains_key(pane_id)
        || is_being_written(core, pane_id)
}

/// Whether the bytes of a message are being written into `pane_id`, and its Enter is still owed.
/// One the person pastes has no run: only its stored state tells of it, however the paste ends.
fn is_being_written(core: &Core, pane_id: &str) -> bool {
    let runs = &core.rendered_views().inbox.typing;
    // ignored: a store that cannot be read refuses the write itself.
    runs.get(pane_id).is_some_and(|run| run.typing)
        || terminal_messages::has_typing(&core.store, pane_id).unwrap_or(false)
}

/// Forgets `pane_id`, whose last message has ended.
pub(crate) fn drop_open(core: &mut Core, pane_id: &str) {
    let inbox = &mut core.rendered_views_mut().inbox;
    inbox.open.remove(pane_id);
    inbox.waiting.remove(pane_id);
}

/// Notes non-passive input on `pane_id`: resets quiet look, cancels late confirmation, and
/// informs `terminal_status`.
pub(super) fn note_input(core: &mut Core, pane_id: &str) {
    let now = core.now_ms();
    let inbox = &mut core.rendered_views_mut().inbox;
    inbox.quiet_looked.remove(pane_id);
    inbox.late_confirm.remove(pane_id);
    inbox.last_input_ms.insert(pane_id.to_owned(), now);
    let count = inbox.inputs.entry(pane_id.to_owned()).or_default();
    *count = count.wrapping_add(1);
    if terminal_status::note_input(core, pane_id) {
        terminal_inbox::reason_changed(core, pane_id);
    }
}

/// Ends every non-final message of `pane_id` as `closed` and drops its in-memory tracking.
pub(in crate::rendered_view) fn close_pane(core: &mut Core, pane_id: &str) {
    let inbox = &mut core.rendered_views_mut().inbox;
    inbox.open.remove(pane_id);
    inbox.waiting.remove(pane_id);
    inbox.typing.remove(pane_id);
    inbox.typed.remove(pane_id);
    inbox.quiet_looked.remove(pane_id);
    inbox.last_input_ms.remove(pane_id);
    inbox.inputs.remove(pane_id);
    inbox.entered_report_at.remove(pane_id);
    inbox.late_confirm.remove(pane_id);
    inbox.in_turn.remove(pane_id);
    let now = core.now_ms();
    let mut closed_ids = Vec::new();
    let closed = StorePort::mutate(
        &mut core.store,
        "engine",
        &Uuid::new_v4().to_string(),
        "terminal_message.close",
        |change| {
            closed_ids = terminal_messages::close_pane_in(change, pane_id, now)?;
            Ok((json!({}), Vec::new()))
        },
    )
    .map_err(errors::storage);
    errors::log_if_failed("engine.terminal_message_close_failed", closed.map(drop));
    terminal_inbox::on_ended(core, &closed_ids);
}

/// Closes messages of panes whose process ended or was replaced.
pub(super) fn forget_stale(core: &mut Core) {
    let stale: Vec<String> = core
        .rendered_views()
        .inbox
        .open
        .iter()
        .filter(|(_, terminal)| !is_alive(core, terminal))
        .map(|(pane, _)| pane.clone())
        .collect();
    for pane in stale {
        close_pane(core, &pane);
    }
}

pub(super) fn told_by_hooks(core: &Core, pane_id: &str) -> bool {
    core.panes
        .get(pane_id)
        .is_some_and(|running| terminal_harness::told_by_hooks(core, &running.stored.pane))
}

/// Starts typing the oldest queued message of `pane_id` when the gate holds and none is in flight.
pub(crate) fn try_type(core: &mut Core, pane_id: &str) {
    if !eligible_pane(core, pane_id) {
        return;
    }
    if !told_by_hooks(core, pane_id) {
        return by_hand::try_type(core, pane_id);
    }
    if !eligible_hooks_now(core, pane_id) {
        return;
    }
    let Some((oldest, terminal)) = next_for(core, pane_id) else {
        return;
    };
    let stored = Stored {
        id: oldest.accepted.id.clone(),
        pane_id: pane_id.to_owned(),
        text: terminal_inbox::typed_text(core, &oldest),
        expected_harness: oldest.accepted.recipient.harness,
        mode: DeliveryMode::ByHooks,
    };
    let id = stored.id.clone();
    begin_run(core, pane_id, &id, terminal);
    let outcome = start_stored(core, stored);
    drive_background(core, pane_id.to_owned(), id, outcome);
}

/// Notes that the message `id` is being tried in `pane_id`.
fn begin_run(core: &mut Core, pane_id: &str, id: &str, terminal: TerminalInstance) {
    let run = Run {
        id: id.to_owned(),
        terminal,
        typing: false,
        confirmed: false,
        by_hand_pid: None,
    };
    let inbox = &mut core.rendered_views_mut().inbox;
    inbox.typing.insert(pane_id.to_owned(), run);
}

/// The message of `pane_id` to type next, and the program to type it into.
fn next_for(core: &mut Core, pane_id: &str) -> Option<(TerminalMessage, TerminalInstance)> {
    Some((oldest(core, pane_id)?, instance_of(core, pane_id)?))
}

/// Whether the harness of its pane is the one `message` was sent to.
fn is_for_front(core: &Core, message: &TerminalMessage) -> bool {
    let to = &message.accepted.recipient;
    harness_matches(core, &to.pane_id, &to.harness)
}

/// The message to type next into the harness of `pane_id`; a pane with none for any harness waits
/// no more.
fn oldest(core: &mut Core, pane_id: &str) -> Option<TerminalMessage> {
    match terminal_messages::queue_heads(&core.store, pane_id).map_err(errors::storage) {
        Ok(heads) => {
            if heads.is_empty() {
                core.rendered_views_mut().inbox.waiting.remove(pane_id);
            }
            heads.into_iter().find(|head| is_for_front(core, head))
        }
        Err(error) => {
            errors::log_if_failed("engine.terminal_message_read_failed", Err(error));
            None
        }
    }
}

/// Whether a message may be typed into `pane_id`. One that waits only for a harness that left asks
/// for no look at the screen, or the tick would come back for it at once, again and again.
fn eligible_pane(core: &Core, pane_id: &str) -> bool {
    if !has_waiting(core, pane_id)
        || is_in_flight(core, pane_id)
        || core.rendered_views().prompts.contains_key(pane_id)
    {
        return false;
    }
    core.panes.get(pane_id).is_some_and(|running| {
        !running.stored.closed
            && running.stored.pane.state != PaneState::Dead
            && terminal_inbox::held(core, &running.stored.pane).is_none()
            // ignored: a store that cannot be read has nothing to type.
            && terminal_messages::queue_heads(&core.store, pane_id)
                .is_ok_and(|heads| heads.iter().any(|head| is_for_front(core, head)))
    })
}

/// Whether the oldest message of a pane whose harness Soyeht started is tried now. After an input
/// the quiet look tries it: what was typed just before a turn ended may not be drawn yet.
fn eligible_hooks_now(core: &Core, pane_id: &str) -> bool {
    gates(core, pane_id) == (true, true, true) && quiet(core, pane_id)
}

/// Whether no input reached the pane for a while.
pub(super) fn quiet(core: &Core, pane_id: &str) -> bool {
    let now = core.now_ms();
    current(core, pane_id)
        .is_some_and(|screen| !within_ms(now, screen.last_input_ms, TERMINAL_QUIET_MS))
}

/// Runs an `Outcome::Offload` chain in the background with no client request behind it.
fn drive_background(core: &mut Core, pane_id: String, id: String, outcome: Result<Outcome>) {
    let Ok(Outcome::Offload(offload)) = outcome else {
        finish_typing(core, &pane_id, &id);
        return;
    };
    let inbox = &mut core.rendered_views_mut().inbox;
    inbox.step = inbox.step.wrapping_add(1);
    let key = format!("inbox.type:{pane_id}:{}", inbox.step);
    let (_, work, late) = offload.into_parts();
    let (pane, message) = (pane_id.clone(), id.clone());
    // A step waits on the supervisor or for the harness to draw: never on a shared worker.
    core.background.run_alone(&key);
    let spawned = core.spawn_prompt_background(
        key,
        move || Ok(work()),
        move |core, apply| {
            let next = match apply {
                Ok(apply) => apply(core),
                Err(error) => Err(error),
            };
            drive_background(core, pane, message, next);
            Ok(())
        },
        |_| true,
    );
    if spawned.is_err() {
        // ignored: the step puts back what it had taken; what it would answer has no reader.
        let _ = late(core);
        finish_typing(core, &pane_id, &id);
    }
}

/// Ends the run of the message `id`; one still in `typing` becomes `needs_you`.
fn finish_typing(core: &mut Core, pane_id: &str, id: &str) {
    let typing = run_of(core, pane_id, id).map(|run| run.typing);
    if typing.is_some() {
        core.rendered_views_mut().inbox.typing.remove(pane_id);
    }
    if typing == Some(true) {
        record(core, id, State::Typing, State::NeedsYou);
    }
}

/// The run of the message `id`, unless the pane types another one by now.
fn run_of<'a>(core: &'a mut Core, pane_id: &str, id: &str) -> Option<&'a mut Run> {
    let runs = &mut core.rendered_views_mut().inbox.typing;
    runs.get_mut(pane_id).filter(|run| run.id == id)
}

/// Commits `queued -> typing` with the key of the terminal input that types the message.
fn commit_typing(core: &mut Core, id: &str, input_key: &str) -> Result<bool> {
    let step = StateChange {
        from: State::Queued,
        to: State::Typing,
        at_ms: core.now_ms(),
        reason: None,
        input_key: Some(input_key),
    };
    commit_state(core, id, &step)
}

/// Commits `queued -> typing` with `input_key` before any byte is written to the terminal.
pub(super) fn mark_typing(
    core: &mut Core,
    pane_id: &str,
    id: &str,
    input_key: &str,
) -> Result<bool> {
    let changed = commit_typing(core, id, input_key)?;
    if changed {
        if let Some(run) = run_of(core, pane_id, id) {
            run.typing = true;
        }
        // With no other message queued, the pane waits no more.
        oldest(core, pane_id);
    }
    Ok(changed)
}

/// Returns a message to `queued` when nothing reached the terminal.
pub(super) fn revert_to_queued(core: &mut Core, pane_id: &str, id: &str) -> Result<()> {
    let step = StateChange {
        from: State::Typing,
        to: State::Queued,
        at_ms: core.now_ms(),
        reason: None,
        input_key: None,
    };
    if !commit_state(core, id, &step)? {
        // The pane closed meanwhile, and its messages with it.
        return Ok(());
    }
    core.rendered_views_mut()
        .inbox
        .waiting
        .insert(pane_id.to_owned());
    if let Some(run) = run_of(core, pane_id, id) {
        run.typing = false;
    }
    Ok(())
}

/// Records `typing -> typed` once the Enter was written whole and arms the confirmation timeout.
/// `reports` were counted when the Enter was about to be written: a turn may have ended by now.
pub(super) fn mark_typed(core: &mut Core, pane_id: &str, id: &str, reports: u64) {
    if !record(core, id, State::Typing, State::Typed) {
        return;
    }
    let (confirmed, by_hand_pid) = run_of(core, pane_id, id).map_or((false, None), |run| {
        run.typing = false;
        (run.confirmed, run.by_hand_pid)
    });
    if by_hand_pid.is_some() {
        core.rendered_views_mut()
            .inbox
            .entered_report_at
            .insert(pane_id.to_owned(), reports);
    }
    let (done_state, confirm) = match by_hand_pid {
        Some(pid) => (State::Unconfirmed, Confirm::Working { pid }),
        None => (State::Delivered, Confirm::Hook),
    };
    if confirmed {
        record(core, id, State::Typed, done_state);
    } else if let Some(terminal) = instance_of(core, pane_id) {
        let since_ms = core.now_ms();
        core.rendered_views_mut().inbox.typed.insert(
            pane_id.to_owned(),
            Typed {
                id: id.to_owned(),
                terminal,
                confirm,
                since_ms,
            },
        );
    }
}

/// Confirms a `typed` message of `terminal` as `delivered` when the next prompt hook arrives.
pub(super) fn prompt_sent(core: &mut Core, terminal: &TerminalInstance) {
    let inbox = &mut core.rendered_views_mut().inbox;
    if let Some(run) = inbox.typing.get_mut(&terminal.pane_id)
        && run.typing
        && run.by_hand_pid.is_none()
        && run.terminal == *terminal
    {
        run.confirmed = true;
        return;
    }
    let matches = inbox
        .typed
        .get(&terminal.pane_id)
        .is_some_and(|t| matches!(t.confirm, Confirm::Hook) && t.terminal == *terminal);
    if !matches {
        paste::sent(core, terminal);
    } else if let Some(typed) = core
        .rendered_views_mut()
        .inbox
        .typed
        .remove(&terminal.pane_id)
    {
        record(core, &typed.id, State::Typed, State::Delivered);
    }
}

/// Stores what became of a message. A failure is logged: nothing waits on it.
/// Says whether it changed.
fn record(core: &mut Core, id: &str, from: State, to: State) -> bool {
    let step = StateChange {
        from,
        to,
        at_ms: core.now_ms(),
        reason: None,
        input_key: None,
    };
    match commit_state(core, id, &step) {
        Ok(changed) => changed,
        Err(error) => {
            errors::log_if_failed("engine.terminal_message_state_failed", Err(error));
            false
        }
    }
}

/// Advances confirmation timeouts and quiet re-arm looks for panes with waiting messages.
pub(super) fn offer(core: &mut Core) {
    let now = core.now_ms();
    let expired: Vec<String> = core
        .rendered_views()
        .inbox
        .typed
        .iter()
        .filter(|(_, typed)| !within_ms(now, typed.since_ms, TERMINAL_CONFIRM_MS))
        .map(|(pane, _)| pane.clone())
        .collect();
    for pane_id in expired {
        let Some(typed) = core.rendered_views_mut().inbox.typed.remove(&pane_id) else {
            continue;
        };
        match typed.confirm {
            Confirm::Hook => {
                record(core, &typed.id, State::Typed, State::Unconfirmed);
            }
            Confirm::Working { pid } => {
                if record(core, &typed.id, State::Typed, State::NeedsYou) {
                    core.rendered_views_mut()
                        .inbox
                        .late_confirm
                        .insert(pane_id, LateConfirm { id: typed.id, pid });
                }
            }
        }
    }
    let waiting: Vec<String> = core
        .rendered_views()
        .inbox
        .waiting
        .iter()
        .cloned()
        .collect();
    for pane_id in waiting {
        offer_quiet_look(core, &pane_id, now);
    }
}

fn quiet_due_ms(core: &Core, pane_id: &str, now: i64) -> Option<(Option<i64>, At, Option<u64>)> {
    if !eligible_pane(core, pane_id) {
        return None;
    }
    let (last_input_ms, changes) = if told_by_hooks(core, pane_id) {
        // Also of a harness that was told to wait: an attempt failed on what its screen showed.
        let screen = current(core, pane_id).filter(|screen| screen.started)?;
        (Some(screen.last_input_ms), Some(screen.changes))
    } else {
        if !by_hand::idle_report_after_enter(core, pane_id) {
            return None;
        }
        let last_input = core
            .rendered_views()
            .inbox
            .last_input_ms
            .get(pane_id)
            .copied();
        (last_input, None)
    };
    let at = look::now_at(core, pane_id)?;
    let (since, span) = match core.rendered_views().inbox.quiet_looked.get(pane_id) {
        Some((seen, when)) if *seen == at => (Some(*when), SAME_SCREEN_MS),
        Some((_, when)) => (Some(*when), TERMINAL_QUIET_MS),
        None => (last_input_ms, TERMINAL_QUIET_MS),
    };
    let quiet_until = since
        .filter(|&when| within_ms(now, when, span))
        .map(|when| when.saturating_add(span));
    let rest_until = look::rests_until(core, pane_id, now);
    Some((quiet_until.max(rest_until), at, changes))
}

fn offer_quiet_look(core: &mut Core, pane_id: &str, now: i64) {
    let Some((due_ms, at, changes)) = quiet_due_ms(core, pane_id, now) else {
        return;
    };
    // A message may have expired since the last look.
    if due_ms.is_some() || oldest(core, pane_id).is_none() {
        return;
    }
    let sight = match changes {
        Some(_) => sight(core, pane_id),
        None => core
            .panes
            .get(pane_id)
            .and_then(|running| running.stored.pane.terminal_harness.as_ref())
            .and_then(|harness| sight_for(core, pane_id, &harness.id)),
    };
    let Some((sight_at, sight)) = sight else {
        return;
    };
    if sight_at != at {
        return;
    }
    core.rendered_views_mut()
        .inbox
        .quiet_looked
        .insert(pane_id.to_owned(), (at, now));
    let pane = pane_id.to_owned();
    let redraws_from = sight.redraws_from();
    look_for_rest(
        core,
        format!("view.quiet:{pane_id}"),
        sight,
        move |core, seen, took| {
            look::rest(core, &pane, took, 0);
            if seen != Seen::Shown {
                if let Some(from) = redraws_from.filter(|_| seen == Seen::NotShown) {
                    terminal_redraw::ask(core, &pane, from);
                }
                return;
            }
            match changes {
                Some(changes) => rested(core, &pane, at, changes),
                None if look::now_at(core, &pane) == Some(at) => try_type(core, &pane),
                None => {}
            }
        },
    );
}

/// Reports the next confirmation timeout or quiet re-arm look to the tick.
pub(super) fn dues(core: &Core, next: &mut Next, now: i64) {
    let inbox = &core.rendered_views().inbox;
    for typed in inbox.typed.values() {
        next.after_ms(now, Some(typed.since_ms), TERMINAL_CONFIRM_MS);
    }
    for pane_id in &inbox.waiting {
        if let Some((due_ms, _, _)) = quiet_due_ms(core, pane_id, now) {
            match due_ms {
                Some(at_ms) => next.at_ms(now, at_ms),
                None => next.now(),
            }
        }
    }
}
