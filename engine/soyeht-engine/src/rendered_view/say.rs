//! `pane.view.say`: a person's message, typed into the pane by the engine (contract 28, section 5).
//!
//! The phone shows a terminal pane as a conversation, and the Enter of a message typed while the
//! harness shows a dialog would choose the option highlighted in it: trust a folder, allow a tool.
//! It does not look at the screen, so it types only when what it was told says the harness
//! waits at its input prompt, and it checks that twice under the Core lock: before the message is
//! pasted, and again before its Enter.
//!
//! What says the harness waits at its prompt is the hook of a turn's end, or the hook of a session
//! start the harness was seen to run with its prompt up. Whatever is told or typed after it says
//! so no more: a prompt sent, a question asked, a tool run, a key of any person.

use crate::errors::{self, Result};
use crate::pane_binding::require_current;
use crate::{core::Core, dispatch::Outcome, model, model::TerminalInstance};
use serde_json::Value;
use soyeht_protocol::{
    PaneState, PaneViewSayParams, RenderedViewState,
    client_policy::{RENDERED_INPUT_SUBMIT, TERMINAL_INPUT_CHUNK_BYTES},
    method, rendered_input,
};

/// What the engine was told of the screen of the harness a pane's process runs. It is kept in
/// memory: after the engine restarts, nothing is known until a hook speaks again.
pub(super) struct Screen {
    /// The process these facts are of; they are nothing once the pane runs another.
    terminal: TerminalInstance,
    /// The harness is past the screens of its start.
    started: bool,
    /// The harness waits at its input prompt.
    idle: bool,
    /// A question was asked while another was held: two dialogs may be stacked and input answers
    /// one of them, so the next end of a turn does not say the harness is at its prompt.
    stacked: bool,
    /// Counts what was told and typed, so a message half typed knows whether anything was.
    changes: u64,
}

fn current<'a>(core: &'a Core, pane_id: &str) -> Option<&'a Screen> {
    core.rendered_views()
        .screens
        .get(pane_id)
        .filter(|screen| require_current(&core.panes, &screen.terminal).is_ok())
}

/// Records one thing told of or typed into the process `terminal`, and tells the clients when
/// the harness's waiting at its prompt changed with it.
fn change(core: &mut Core, terminal: &TerminalInstance, told: impl FnOnce(&mut Screen)) {
    let fresh = || Screen {
        terminal: terminal.clone(),
        started: false,
        idle: false,
        stacked: false,
        changes: 0,
    };
    let screen = core
        .rendered_views_mut()
        .screens
        .entry(terminal.pane_id.clone())
        .or_insert_with(fresh);
    if screen.terminal != *terminal {
        *screen = fresh();
    }
    let was = screen.idle;
    told(screen);
    screen.changes += 1;
    if screen.idle != was {
        errors::log_if_failed(
            "engine.view_idle_tell_failed",
            super::tell(core, &terminal.pane_id, None),
        );
    }
}

/// The harness of a process said which session it is, or its log says it runs another one.
/// `ready` says the word came from a start after which it waits at its prompt.
pub(super) fn session_told(core: &mut Core, terminal: &TerminalInstance, ready: bool) {
    change(core, terminal, |screen| {
        screen.started |= ready;
        screen.idle = ready;
        screen.stacked &= !ready;
    });
}

/// The hook says a dialog is shown. Called before the caller replaces the question held.
pub(super) fn asked(core: &mut Core, terminal: &TerminalInstance) {
    let another = core
        .rendered_views()
        .prompts
        .contains_key(&terminal.pane_id);
    change(core, terminal, |screen| {
        screen.started = true;
        screen.idle = false;
        screen.stacked |= another;
    });
}

/// A hook of a turn: a tool or a subagent started, a tool ran, a prompt was sent, or, with
/// `turn_ended`, the turn is over. The harness is then back at its prompt, unless a question is
/// still held or two were stacked, when a dialog may be on the screen. Called before the caller
/// ends the question held.
pub(super) fn settled(core: &mut Core, terminal: &TerminalInstance, turn_ended: bool) {
    let held = core
        .rendered_views()
        .prompts
        .contains_key(&terminal.pane_id);
    change(core, terminal, |screen| {
        screen.started = true;
        screen.idle = turn_ended && !held && !screen.stacked;
        screen.stacked &= !turn_ended;
    });
}

/// Somebody typed into the pane: a draft, a menu or a prompt on its way may be on the screen now.
pub(super) fn typed(core: &mut Core, pane_id: &str) {
    if let Some(terminal) = current(core, pane_id).map(|screen| screen.terminal.clone()) {
        change(core, &terminal, |screen| screen.idle = false);
    }
}

/// Lets go of what was known of the processes that are gone.
pub(super) fn forget_stale(core: &mut Core) {
    let stale: Vec<String> = core
        .rendered_views()
        .screens
        .iter()
        .filter(|(_, screen)| require_current(&core.panes, &screen.terminal).is_err())
        .map(|(pane, _)| pane.clone())
        .collect();
    for pane in stale {
        core.rendered_views_mut().screens.remove(&pane);
    }
}

/// Whether the engine is told of the dialogs of the harness `pane_id` runs: Soyeht started it in
/// the pane, so with its hooks, and every release of it that the view shows tells its dialog
/// (the clients' `renderedDialogHarnesses`). A harness a person started and wired by hand may tell
/// its session and no dialog. Never where nothing may be typed unseen.
fn reports_questions(core: &Core, pane_id: &str) -> bool {
    if !types_unseen(cfg!(windows)) {
        return false;
    }
    let Some(session) = core.terminal_harnesses.get(pane_id) else {
        return false;
    };
    let started = TerminalInstance {
        pane_id: pane_id.to_owned(),
        instance_key: session.spawn.instance_key.clone(),
        generation: session.spawn.generation,
    };
    let id = super::harness_of(core, pane_id);
    require_current(&core.panes, &started).is_ok()
        && id == session.harness.id()
        && id
            .and_then(soyeht_transcript::harness)
            // Its dialog was seen. Whether its questions get answers on the phone says nothing
            // here: a message waits for any of them.
            .is_some_and(|harness| {
                harness.dialog.told_by_every_release && !harness.dialog.answers.is_empty()
            })
}

/// What a page says a client may send through `pane.view.say`: whether the dialogs are reported,
/// whether the harness is past its start, and whether it waits at its prompt now.
pub(super) fn gates(core: &Core, pane_id: &str) -> (bool, bool, bool) {
    let screen = current(core, pane_id);
    (
        reports_questions(core, pane_id),
        screen.is_some_and(|screen| screen.started),
        screen.is_some_and(|screen| screen.idle),
    )
}

/// Whether the engine may type into a harness without looking at its screen. Not on Windows: a
/// pseudo console has no foreground group to say who reads it and `cmd.exe` knows no paste
/// markers, so ADR 0165 (rule 4) asks for a check of the screen there before anything is typed,
/// and `pane.view.say` makes none (the engine looks at the screen for a question's answers only).
pub(super) const fn types_unseen(windows: bool) -> bool {
    !windows
}

/// Why the message may not be typed, apart from the harness's being busy.
fn check(core: &Core, said: &PaneViewSayParams) -> Result<()> {
    let pane_id = said.pane_id.as_str();
    let pane = super::terminal_pane(core, pane_id)?;
    let after = said
        .after_seq
        .parse::<u64>()
        .map_err(|_| errors::invalid("afterSeq must be a number"))?;
    if pane.state == PaneState::Dead {
        return Err(errors::stale_reference("The process of the pane has ended"));
    }
    let pastes = super::harness_of(core, pane_id)
        .and_then(soyeht_transcript::harness)
        .is_some_and(|harness| harness.prompt.bracketed_paste);
    if !reports_questions(core, pane_id) || !pastes {
        return Err(errors::terminal_only(
            "The engine does not know the screens of this harness",
        ));
    }
    if !current(core, pane_id).is_some_and(|screen| screen.started) {
        return Err(errors::terminal_only(
            "The harness is not known to be past its start",
        ));
    }
    if core.rendered_views().prompts.contains_key(pane_id) {
        return Err(errors::stale_reference("The harness waits on a question"));
    }
    let binding = super::record_binding(core, pane_id);
    let unchanged = core
        .rendered_views()
        .entries
        .get(pane_id)
        .is_some_and(|entry| {
            entry.epoch == said.epoch
                && entry.state == RenderedViewState::Live
                && binding.is_some_and(|binding| binding.session == entry.session)
                && !entry.view.page(Some(after), Some(1)).reset
                && !entry.view.asked_since(after)
        });
    unchanged
        .then_some(())
        .ok_or_else(|| errors::stale_reference("The view changed since it was read"))
}

/// `pane.view.say`.
pub(crate) fn say(core: &mut Core, connection: &str, params: &Value) -> Result<Outcome> {
    let said: PaneViewSayParams = model::typed_params(params)?;
    let fingerprint = crate::auth::call_fingerprint(method::PANE_VIEW_SAY, params);
    if let Some(told) = core.typed_before(connection, &said.idempotency_key, &fingerprint)? {
        return Ok(Outcome::Reply(told));
    }
    check(core, &said)?;
    if !current(core, &said.pane_id).is_some_and(|screen| screen.idle) {
        return Err(errors::harness_busy(
            "The harness is not known to wait at its prompt",
        ));
    }
    let paste = rendered_input::paste(&said.text)
        .ok_or_else(|| errors::invalid("There is no message to type"))?;
    if paste.len() + RENDERED_INPUT_SUBMIT.len() > TERMINAL_INPUT_CHUNK_BYTES {
        return Err(errors::invalid("The message is longer than one input"));
    }
    let message = core.begin_message(
        connection,
        &said.pane_id,
        &paste,
        (said.idempotency_key.clone(), fingerprint),
    )?;
    // Counted with this message's own input: whatever comes after it holds the Enter back.
    let seen = current(core, &said.pane_id).map(|screen| screen.changes);
    let pauses = [
        core.hooks.view_say_before_paste(),
        core.hooks.view_say_after_paste(),
    ];
    Ok(message.type_then_submit(
        paste.into_bytes(),
        RENDERED_INPUT_SUBMIT,
        pauses,
        move |core, pasted| {
            let undisturbed = current(core, &said.pane_id).map(|screen| screen.changes) == seen;
            if pasted == 0 {
                // Nothing reached the terminal: the screen is what it was.
                if undisturbed && let Some(screen) = current(core, &said.pane_id) {
                    let terminal = screen.terminal.clone();
                    change(core, &terminal, |screen| screen.idle = true);
                }
                return Ok(());
            }
            check(core, &said)?;
            undisturbed.then_some(()).ok_or_else(|| {
                errors::harness_busy("Something reached the harness while the message was typed")
            })
        },
    ))
}
