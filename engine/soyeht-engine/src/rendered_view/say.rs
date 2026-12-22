//! A message typed into the harness of a terminal pane by the engine (contract 28, section 5): a
//! person's, sent with `pane.view.say`, or an agent's ([`type_message`]).
//!
//! The phone shows a terminal pane as a conversation, and the Enter of a message typed while the
//! harness shows a dialog would choose the option highlighted in it: trust a folder, allow a tool.
//! The engine does not see the screen, so it types only when what it was told says the harness
//! waits at its input prompt, and it checks that twice under the Core lock: before the message is
//! pasted, and again before its Enter.
//!
//! What says the harness waits at its prompt is the hook of a turn's end, or the hook of a session
//! start the harness was seen to run with its prompt up. Whatever is told or typed after it says
//! so no more: a prompt sent, a question asked, a tool run, a key of any person.
//!
//! What a person typed and did not send stays in the input line, and a message typed after it
//! would be sent with it. So a message also waits while the line may hold such a draft: from any
//! input, which no turn's end takes back, until the harness says a prompt was sent.

use crate::errors::{self, Result};
use crate::pane_binding::require_current;
use crate::{core::Core, dispatch::Outcome, input::Typist, model, model::TerminalInstance};
use serde_json::{Value, json};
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
    /// The input line may hold text that was typed and not sent. No key is read for it: any input
    /// may have left some, and so may what was typed before the first word of the harness.
    drafted: bool,
    /// Counts what was told and typed, so a message half typed knows whether anything was.
    changes: u64,
}

impl Screen {
    /// Whether a message typed now is submitted by its Enter, alone.
    fn takes_message(&self) -> bool {
        self.idle && !self.drafted
    }
}

/// What a hook of a turn says of it.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Step {
    /// A prompt was sent: the input line is empty, and the harness works.
    Sent,
    /// A tool ran.
    Working,
    /// The turn is over and the harness is back at its prompt.
    Ended,
}

fn current<'a>(core: &'a Core, pane_id: &str) -> Option<&'a Screen> {
    core.rendered_views()
        .screens
        .get(pane_id)
        .filter(|screen| require_current(&core.panes, &screen.terminal).is_ok())
}

/// Records one thing told of or typed into the process `terminal`, and tells the clients when
/// whether the harness takes a message changed with it.
fn change(core: &mut Core, terminal: &TerminalInstance, told: impl FnOnce(&mut Screen)) {
    let fresh = || Screen {
        terminal: terminal.clone(),
        started: false,
        idle: false,
        drafted: true,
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
    let was = screen.takes_message();
    told(screen);
    screen.changes += 1;
    if screen.takes_message() != was {
        errors::log_if_failed(
            "engine.view_idle_tell_failed",
            super::tell(core, &terminal.pane_id, None),
        );
    }
}

/// The harness of a process said which session it is, or its log says it runs another one.
/// `ready` says the word came from a start after which it waits at its prompt, a new one.
pub(super) fn session_told(core: &mut Core, terminal: &TerminalInstance, ready: bool) {
    change(core, terminal, |screen| {
        screen.started |= ready;
        screen.idle = ready;
        screen.drafted &= !ready;
    });
}

/// The hook says a dialog is shown.
pub(super) fn asked(core: &mut Core, terminal: &TerminalInstance) {
    change(core, terminal, |screen| {
        screen.started = true;
        screen.idle = false;
    });
}

/// A hook of a turn. The end of one says nothing of a draft: it was typed while the harness worked.
pub(super) fn settled(core: &mut Core, terminal: &TerminalInstance, step: Step) {
    change(core, terminal, |screen| {
        screen.started = true;
        screen.idle = step == Step::Ended;
        screen.drafted &= step != Step::Sent;
    });
}

/// Somebody typed into the pane: a draft, a menu or a prompt on its way may be on the screen now.
/// What went `to_dialog`, the answer of a question, left nothing in the input line.
pub(super) fn typed(core: &mut Core, pane_id: &str, to_dialog: bool) {
    if let Some(terminal) = current(core, pane_id).map(|screen| screen.terminal.clone()) {
        change(core, &terminal, |screen| {
            screen.idle = false;
            screen.drafted |= !to_dialog;
        });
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
/// the pane, so with its hooks, and the engine knows its dialog. A harness a person started and
/// wired by hand may tell its session and no dialog.
fn reports_questions(core: &Core, pane_id: &str) -> bool {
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
            .is_some_and(|harness| !harness.dialog.tools.is_empty())
}

/// What a page says a client may send through `pane.view.say`: whether the dialogs are reported,
/// whether the harness is past its start, and whether it waits at an empty prompt now.
pub(super) fn gates(core: &Core, pane_id: &str) -> (bool, bool, bool) {
    let screen = current(core, pane_id);
    (
        reports_questions(core, pane_id),
        screen.is_some_and(|screen| screen.started),
        screen.is_some_and(Screen::takes_message),
    )
}

/// Why no message may be typed into the harness of `pane_id` now, whoever it is from, apart from
/// the harness's being busy.
fn typeable(core: &Core, pane_id: &str) -> Result<()> {
    let pane = super::terminal_pane(core, pane_id)?;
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
    if super::prompt::is_held(core, pane_id) {
        return Err(errors::stale_reference("The harness waits on a question"));
    }
    Ok(())
}

/// Whether the view is still the one the person read before saying `said`.
fn unchanged(core: &Core, said: &PaneViewSayParams) -> Result<()> {
    let pane_id = said.pane_id.as_str();
    let after = said
        .after_seq
        .parse::<u64>()
        .map_err(|_| errors::invalid("afterSeq must be a number"))?;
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

/// Whether the last look at the foreground program of the terminal found the harness the pane
/// runs, and not an editor or a shell the harness gave its place to.
fn in_foreground(core: &Core, pane_id: &str) -> Result<()> {
    core.panes
        .get(pane_id)
        .and_then(|running| running.stored.pane.terminal_harness.as_ref())
        .is_some_and(|seen| super::harness_of(core, pane_id) == Some(seen.id.as_str()))
        .then_some(())
        .ok_or_else(|| {
            errors::harness_busy("The harness is not known to be in front in its terminal")
        })
}

/// `pane.view.say`.
pub(crate) fn say(core: &mut Core, connection: &str, params: &Value) -> Result<Outcome> {
    let said: PaneViewSayParams = model::typed_params(params)?;
    let message = Typed {
        pane_id: said.pane_id.clone(),
        text: said.text.clone(),
        key: said.idempotency_key.clone(),
        fingerprint: crate::auth::call_fingerprint(method::PANE_VIEW_SAY, params),
    };
    type_checked(core, Typist::Client(connection), message, move |core| {
        typeable(core, &said.pane_id)?;
        unchanged(core, &said)
    })
}

/// Types the message `text` of an agent into the harness of the terminal pane `pane_id`, once for
/// its `key`: nobody looked at a view of the pane, so what stands in for the cursor of
/// `pane.view.say` is that the harness was last seen in front in its terminal. It answers and
/// refuses as `pane.view.say` does.
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "the queue of messages to terminal panes will call it"
    )
)]
pub(crate) fn type_message(
    core: &mut Core,
    pane_id: &str,
    text: &str,
    key: &str,
) -> Result<Outcome> {
    let message = Typed {
        pane_id: pane_id.to_owned(),
        text: text.to_owned(),
        key: key.to_owned(),
        fingerprint: crate::auth::call_fingerprint("type_message", &json!([pane_id, text])),
    };
    let pane_id = pane_id.to_owned();
    type_checked(core, Typist::Engine, message, move |core| {
        typeable(core, &pane_id)?;
        in_foreground(core, &pane_id)
    })
}

/// A message to type, with the key it is typed once for.
struct Typed {
    pane_id: String,
    text: String,
    key: String,
    fingerprint: String,
}

/// Types `message` while `check` passes and the harness waits at an empty prompt: its paste, and
/// then, when `check` passes again and nothing reached the harness meanwhile, its Enter.
fn type_checked(
    core: &mut Core,
    typist: Typist,
    message: Typed,
    check: impl Fn(&Core) -> Result<()> + Send + 'static,
) -> Result<Outcome> {
    let Typed {
        pane_id,
        text,
        key,
        fingerprint,
    } = message;
    if let Some(told) = core.typed_before(typist, &key, &fingerprint)? {
        return Ok(Outcome::Reply(told));
    }
    check(core)?;
    if !current(core, &pane_id).is_some_and(Screen::takes_message) {
        return Err(errors::harness_busy(
            "The harness is not known to wait at an empty prompt",
        ));
    }
    let paste = rendered_input::paste(&text)
        .ok_or_else(|| errors::invalid("There is no message to type"))?;
    if paste.len() + RENDERED_INPUT_SUBMIT.len() > TERMINAL_INPUT_CHUNK_BYTES {
        return Err(errors::invalid("The message is longer than one input"));
    }
    let message = core.begin_message(typist, &pane_id, &paste, (key, fingerprint))?;
    // Counted with this message's own input: whatever comes after it holds the Enter back.
    let seen = current(core, &pane_id).map(|screen| screen.changes);
    let pauses = [
        core.hooks.view_say_before_paste(),
        core.hooks.view_say_after_paste(),
    ];
    Ok(message.type_then_submit(
        paste.into_bytes(),
        RENDERED_INPUT_SUBMIT,
        pauses,
        move |core, pasted| {
            let undisturbed = current(core, &pane_id).map(|screen| screen.changes) == seen;
            if pasted == 0 {
                // Nothing reached the terminal: the screen is what it was.
                if undisturbed && let Some(screen) = current(core, &pane_id) {
                    let terminal = screen.terminal.clone();
                    change(core, &terminal, |screen| {
                        screen.idle = true;
                        screen.drafted = false;
                    });
                }
                return Ok(());
            }
            check(core)?;
            undisturbed.then_some(()).ok_or_else(|| {
                errors::harness_busy("Something reached the harness while the message was typed")
            })
        },
    ))
}
