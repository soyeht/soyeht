//! `pane.view.say`: a person's message, typed into the pane by the engine (contract 28, section 5).
//!
//! The phone shows a terminal pane as a conversation, and the Enter of a message typed while the
//! harness shows a dialog would choose the option highlighted in it: trust a folder, allow a tool.
//! A client can only check what it last read, so the engine checks here, under the same hold of
//! the Core lock that takes the input's turn, what it has been told up to now.
//!
//! The engine does not see the screen. It types only for a harness whose dialogs it is told of,
//! only once that harness said its session started (a trust or sign-in screen comes before), and
//! only while every question it asked is known to be over: the harness's hook said so, or the
//! person chose an answer on the phone. Input of another kind ends the item of a question
//! (`input_sent`), but it may only have moved the highlight and left the dialog there.

use crate::{
    core::Core,
    dispatch::Outcome,
    errors::{self, Result},
    model::{self, TerminalInstance},
    pane_binding::require_current,
};
use serde_json::Value;
use soyeht_protocol::{
    PaneMode, PaneState, PaneViewAskParams, PaneViewSayParams, RenderedViewState,
    client_policy::TERMINAL_INPUT_CHUNK_BYTES, method, rendered_input,
};

/// The most questions of one process kept as not known to be over; a harness shows a few at most.
const OPEN_QUESTIONS: usize = 64;

/// What the engine knows of the screen of the harness a pane's process runs.
pub(super) struct Screen {
    /// The process these facts are of; they are nothing once the pane runs another.
    terminal: TerminalInstance,
    session_started: bool,
    /// The tool and line of each question asked and not yet known to be over, oldest first.
    open: Vec<(String, String)>,
}

fn screen_of<'a>(core: &'a mut Core, terminal: &TerminalInstance) -> &'a mut Screen {
    let fresh = || Screen {
        terminal: terminal.clone(),
        session_started: false,
        open: Vec::new(),
    };
    let screen = core
        .rendered_views_mut()
        .screens
        .entry(terminal.pane_id.clone())
        .or_insert_with(fresh);
    if screen.terminal != *terminal {
        *screen = fresh();
    }
    screen
}

fn current<'a>(core: &'a Core, pane_id: &str) -> Option<&'a Screen> {
    core.rendered_views()
        .screens
        .get(pane_id)
        .filter(|screen| require_current(&core.panes, &screen.terminal).is_ok())
}

/// The harness of a process said which session it is. `changed` says it is another session than
/// the one it said before: what the old one asked is gone with it.
pub(super) fn session_started(core: &mut Core, terminal: &TerminalInstance, changed: bool) {
    let screen = screen_of(core, terminal);
    screen.session_started = true;
    if changed {
        screen.open.clear();
    }
}

/// Forgets one question about `tool` and `summary`: two calls that look the same are two dialogs.
fn close_one(open: &mut Vec<(String, String)>, tool: &str, summary: &str) {
    if let Some(found) = open.iter().position(|(t, s)| t == tool && s == summary) {
        open.remove(found);
    }
}

/// The hook says a dialog is shown.
pub(super) fn asked(core: &mut Core, terminal: &TerminalInstance, tool: &str, summary: &str) {
    let open = &mut screen_of(core, terminal).open;
    open.push((tool.to_owned(), summary.to_owned()));
    if open.len() > OPEN_QUESTIONS {
        open.remove(0);
    }
}

/// The hook says a dialog is over. One that names no call (a turn ended, a prompt was sent) says
/// that none is left, and that the harness runs a session: after a restart of the engine, which
/// forgot it, the next turn says it again. One that names a call ends that call's question alone.
pub(super) fn settled(core: &mut Core, terminal: &TerminalInstance, told: &PaneViewAskParams) {
    let screen = screen_of(core, terminal);
    if told.tool.is_none() && told.summary.is_none() {
        screen.session_started = true;
        screen.open.clear();
    } else {
        let tool = told.tool.as_deref().unwrap_or_default();
        let summary = told.summary.as_deref().unwrap_or_default();
        close_one(&mut screen.open, tool, summary);
    }
}

/// The phone's answer of the question about `tool` and `summary` reached the dialog.
pub(super) fn answered(core: &mut Core, pane_id: &str, tool: &str, summary: &str) {
    if let Some(screen) = core.rendered_views_mut().screens.get_mut(pane_id) {
        close_one(&mut screen.open, tool, summary);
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

/// What a page says a client may type through `pane.view.say`: whether the dialogs are reported,
/// and whether the session has started.
pub(super) fn gates(core: &Core, pane_id: &str) -> (bool, bool) {
    let started = current(core, pane_id).is_some_and(|screen| screen.session_started);
    (reports_questions(core, pane_id), started)
}

/// Why the message may not be typed now, when it may not.
fn check(core: &Core, said: &PaneViewSayParams) -> Result<()> {
    let pane_id = said.pane_id.as_str();
    let pane = core
        .pane(pane_id)
        .map_err(|_| errors::invalid("Unknown pane"))?;
    if pane.stored.closed || pane.stored.pane.mode != PaneMode::Terminal {
        return Err(errors::invalid("Only a terminal pane has a rendered view"));
    }
    let after = said
        .after_seq
        .parse::<u64>()
        .map_err(|_| errors::invalid("afterSeq must be a number"))?;
    if pane.stored.pane.state == PaneState::Dead {
        return Err(errors::stale_reference("The process of the pane has ended"));
    }
    let (reports, started) = gates(core, pane_id);
    if !reports {
        return Err(errors::terminal_only(
            "The engine is not told of the questions of this harness",
        ));
    }
    if !started {
        return Err(errors::terminal_only(
            "The harness has not said that its session started",
        ));
    }
    if core.rendered_views().prompts.contains_key(pane_id) {
        return Err(errors::stale_reference("The harness waits on a question"));
    }
    if current(core, pane_id).is_some_and(|screen| !screen.open.is_empty()) {
        return Err(errors::terminal_only(
            "A question may still be on the screen of the harness",
        ));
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
    let message = rendered_input::message(&said.text)
        .ok_or_else(|| errors::invalid("There is no message to type"))?;
    if message.len() > TERMINAL_INPUT_CHUNK_BYTES {
        return Err(errors::invalid("The message is longer than one input"));
    }
    core.type_whole(
        connection,
        &said.pane_id,
        message.into_bytes(),
        said.idempotency_key,
        fingerprint,
    )
}
