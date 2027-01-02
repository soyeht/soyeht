//! `pane.view.say`: a person's message, typed into the pane by the engine (contract 28, section 5).
//!
//! The phone shows a terminal pane as a conversation, and the Enter of a message typed while the
//! harness shows a dialog would choose the option highlighted in it: trust a folder, allow a tool.
//! So the engine types only when what it was told says the harness waits at its input prompt and
//! the pane's screen shows that prompt, and it checks both twice: before the message is pasted,
//! and again before its Enter, on a screen that shows the pasted message in the input line. A
//! harness the engine finds running when it starts is told of by its screen (`unheard`).
//!
//! What says the harness waits at its prompt is the hook of a turn's end, the hook of a session
//! start the harness was seen to run with its prompt up, or, after an interrupt, which no hook
//! tells, the screen. Whatever is told or typed after it says so no more: a prompt sent, a question
//! asked, a tool run, a key of any person.

mod entering;
pub(crate) mod inbox;
mod target;

pub(super) use inbox::{Inbox, close_pane};

use super::look::{self, At, Seen};
use crate::errors::{self, Result};
use crate::pane_binding::require_current;
use crate::{
    core::Core,
    dispatch::Outcome,
    input::Reached,
    model,
    model::TerminalInstance,
    offload::Offload,
    screen::{GaveUp, Look},
    tick_due::{Next, Pause},
};
use entering::{Before, Entering};
use serde_json::Value;
use soyeht_protocol::{PaneState, client_policy::RENDERED_INPUT_SUBMIT, method, rendered_input};
use soyeht_transcript::ShownPrompt;
use std::time::{Duration, Instant};
use target::{DeliveryMode, Said, SeenMark, Stored, Target};

/// How many times the screen is looked at for the empty prompt after an interrupt.
const REST_LOOKS: u8 = 8;
/// What a request is told when a look at the screen outlives its deadline.
const SCREEN_TIMEOUT: &str = "The pane's screen could not be read in time";

/// What the engine was told of the screen of the harness a pane's process runs. It is kept in
/// memory: after the engine restarts, nothing is known until a hook speaks again.
pub(super) struct Screen {
    /// The process these facts are of; they are nothing once the pane runs another.
    terminal: TerminalInstance,
    /// The harness is past the screens of its start.
    started: bool,
    /// The harness waits at its input prompt.
    idle: bool,
    /// A message the engine pasted may still be in the input line, its Enter not written.
    left: bool,
    /// A person typed into the pane since that message was left there.
    typed_since_left: bool,
    /// When non-passive input last reached the pane.
    last_input_ms: i64,
    /// The looks for the empty prompt still to be taken, after an interrupt.
    rest: Option<Rest>,
    /// Counts what was told and typed, so a message half typed knows whether anything was.
    changes: u64,
}

/// The looks for the prompt of a turn that was interrupted.
#[derive(Clone, Copy)]
struct Rest {
    next: Pause,
    left: u8,
}

fn current<'a>(core: &'a Core, pane_id: &str) -> Option<&'a Screen> {
    core.rendered_views()
        .screens
        .get(pane_id)
        .filter(|screen| require_current(&core.panes, &screen.terminal).is_ok())
}

/// How many things have been told of or typed into the harness of `pane_id`.
pub(super) fn told_of(core: &Core, pane_id: &str) -> u64 {
    current(core, pane_id).map_or(0, |screen| screen.changes)
}

/// The screen of a process nothing was told of yet.
fn fresh_screen(terminal: TerminalInstance, last_input_ms: i64) -> Screen {
    Screen {
        terminal,
        started: false,
        idle: false,
        left: false,
        typed_since_left: false,
        last_input_ms,
        rest: None,
        changes: 0,
    }
}

/// Records one thing told of or typed into the process `terminal`, and tells the clients when
/// the harness's start or waiting at its prompt changed with it.
fn change(core: &mut Core, terminal: &TerminalInstance, told: impl FnOnce(&mut Screen)) {
    // What was typed before the engine knew of this process is not recorded: it may be just now.
    let last_input_ms = core.now_ms();
    let fresh = || fresh_screen(terminal.clone(), last_input_ms);
    let screen = core
        .rendered_views_mut()
        .screens
        .entry(terminal.pane_id.clone())
        .or_insert_with(fresh);
    if screen.terminal != *terminal {
        *screen = fresh();
    }
    let was = screen.idle;
    let was_started = screen.started;
    screen.rest = None;
    told(screen);
    screen.changes += 1;
    if screen.idle != was || screen.started != was_started {
        errors::log_if_failed(
            "engine.view_idle_tell_failed",
            super::tell(core, &terminal.pane_id, None),
        );
        crate::terminal_inbox::reason_changed(core, &terminal.pane_id);
    }
}

/// The harness of a process said which session it is, or its log says it runs another one.
/// `ready` says the word came from a start after which it waits at its prompt.
pub(super) fn session_told(core: &mut Core, terminal: &TerminalInstance, ready: bool) {
    change(core, terminal, |screen| {
        screen.started |= ready;
        screen.idle = ready;
    });
    if ready {
        inbox::try_type(core, &terminal.pane_id);
    }
}

/// The hook says a turn ended and its questions are settled: try the next waiting message.
pub(super) fn turn_ended(core: &mut Core, pane_id: &str) {
    inbox::try_type(core, pane_id);
}

/// The hook says a dialog is shown.
pub(super) fn asked(core: &mut Core, terminal: &TerminalInstance) {
    change(core, terminal, |screen| {
        screen.started = true;
        screen.idle = false;
    });
}

/// A hook of a turn: a tool or a subagent started, a tool ran, a prompt was sent, or, with
/// `turn_ended`, the turn is over and every question asked in it with it: the harness is back at
/// its prompt. A dialog that outlived the turn is refused by the look at the screen.
pub(super) fn settled(core: &mut Core, terminal: &TerminalInstance, turn_ended: bool) {
    change(core, terminal, |screen| {
        screen.started = true;
        screen.idle = turn_ended;
    });
}

/// Marks the screen of `pane_id` not at its prompt, arming looks for the empty prompt when
/// `rest` holds. Real `input` also records `last_input_ms`.
fn not_at_rest(core: &mut Core, pane_id: &str, rest: bool, input: bool) {
    let now = core.now_ms();
    let next = Pause::new(now, look::LOOK_AFTER_MS);
    if let Some(terminal) = current(core, pane_id).map(|screen| screen.terminal.clone()) {
        change(core, &terminal, |screen| {
            screen.idle = false;
            if input {
                screen.last_input_ms = now;
            }
            screen.rest = (rest && screen.started).then_some(Rest {
                next,
                left: REST_LOOKS,
            });
        });
    }
}

/// Somebody typed into the pane: a draft, a menu or a prompt on its way may be on the screen now.
/// After an `interrupt` of a harness past its start, the screen is looked at to say when the
/// harness is back at its prompt, which no hook does.
pub(super) fn typed(core: &mut Core, pane_id: &str, interrupt: bool) {
    super::unheard::touched(core, pane_id);
    inbox::note_input(core, pane_id);
    not_at_rest(core, pane_id, interrupt, true);
}

/// A person typed into the pane. A message left in its input line is still there: an arrow or a
/// letter does not remove it, so nothing is forgotten until the line is known to be empty.
pub(super) fn person_typed(core: &mut Core, pane_id: &str) {
    if current(core, pane_id).is_none() {
        return;
    }
    if let Some(screen) = core.rendered_views_mut().screens.get_mut(pane_id) {
        screen.typed_since_left = screen.left;
    }
}

/// The harness's hook says a prompt was submitted. After a person typed, what stood in the input
/// line went with it or was erased before, so a message left there is there no more.
pub(super) fn prompt_sent(core: &mut Core, terminal: &TerminalInstance) {
    let screens = &mut core.rendered_views_mut().screens;
    if let Some(screen) = screens.get_mut(&terminal.pane_id)
        && screen.terminal == *terminal
        && screen.typed_since_left
    {
        screen.left = false;
        screen.typed_since_left = false;
    }
    inbox::prompt_sent(core, terminal);
}

/// The harness is not at its prompt after all, whatever the hooks said, or is not known to be:
/// the screen is looked at to say when it is, as after an interrupt.
fn look_until_at_rest(core: &mut Core, pane_id: &str) {
    not_at_rest(core, pane_id, true, false);
}

fn left(core: &Core, pane_id: &str) -> bool {
    current(core, pane_id).is_some_and(|screen| screen.left)
}

/// Records whether a message the engine pasted may still be in the input line: it is in the one of
/// the process `typed_into`, or in none. It is not something told or typed: it changes no count
/// and announces nothing.
fn set_left(core: &mut Core, pane_id: &str, typed_into: Option<&TerminalInstance>) {
    if let Some(terminal) = typed_into {
        if require_current(&core.panes, terminal).is_err() {
            return;
        }
        // Its hooks told nothing yet. One started by hand has none, and is read off its screen.
        if current(core, pane_id).is_none() && inbox::told_by_hooks(core, pane_id) {
            let screen = fresh_screen(terminal.clone(), core.now_ms());
            let screens = &mut core.rendered_views_mut().screens;
            screens.insert(pane_id.to_owned(), screen);
        }
    }
    if current(core, pane_id).is_some()
        && let Some(screen) = core.rendered_views_mut().screens.get_mut(pane_id)
    {
        screen.left = typed_into.is_some();
        screen.typed_since_left = false;
    }
}

/// What one look at the input prompt reads, copied under the lock.
pub(super) struct Sight {
    look: Look,
    prompt: &'static ShownPrompt,
    within: Duration,
}

impl Sight {
    /// Where the output this look replays starts, of a program that draws its input line in a box:
    /// it draws only what changed, and all of its screen at a new size. Any other goes on below
    /// what it drew, and at a new size would leave that twice.
    fn redraws_from(&self) -> Option<u64> {
        self.prompt.boxed.as_ref().map(|_| self.look.from())
    }

    /// Replays the screen and asks `shows` of its rows. Off the Core lock.
    fn read(&self, shows: fn(&ShownPrompt, &[String]) -> bool) -> Seen {
        match self.look.rows(self.within, Some(self.prompt)) {
            Ok(rows) if shows(self.prompt, &rows) => Seen::Shown,
            Ok(_) => Seen::NotShown,
            Err(gave_up) => Seen::GaveUp(gave_up),
        }
    }
}

/// What a look for a message saw.
enum Looked {
    Prompt(Prompted),
    NoPrompt,
    GaveUp(GaveUp),
}

/// The input prompt as a look saw it.
struct Prompted {
    /// The rows of the input line.
    input: Vec<String>,
    bare: bool,
    working: bool,
    takes: bool,
    holds: bool,
}

impl Sight {
    /// The input prompt the screen shows, `message` being the one to be typed. Off the Core lock.
    fn prompted(&self, message: &str) -> Looked {
        let rows = match self.look.rows(self.within, Some(self.prompt)) {
            Ok(rows) => rows,
            Err(gave_up) => return Looked::GaveUp(gave_up),
        };
        let prompt = self.prompt;
        match prompt.input_holding(&rows, message) {
            Some(input) => Looked::Prompt(Prompted {
                input: input.to_vec(),
                bare: prompt.bare(&rows),
                working: prompt.works_holding(&rows, message),
                takes: prompt.takes(&rows),
                holds: prompt.holds(&rows, message),
            }),
            None => Looked::NoPrompt,
        }
    }
}

/// Replays the screen `sight` copied, off the Core lock, asks it for the prompt at rest and gives
/// what was seen to `then`, with how long that took.
pub(super) fn look_for_rest(
    core: &mut Core,
    job: String,
    sight: Sight,
    then: impl FnOnce(&mut Core, Seen, Duration) + Send + 'static,
) -> bool {
    if !core.background.accepts(&job) {
        return false;
    }
    let started = Instant::now();
    let spawned = core.spawn_prompt_background(
        job,
        move || {
            let started = Instant::now();
            Ok((sight.read(ShownPrompt::rests), started.elapsed()))
        },
        move |core, seen| {
            let (seen, took) =
                seen.unwrap_or_else(|_| (Seen::GaveUp(GaveUp::TooSlow), started.elapsed()));
            then(core, seen, took);
            Ok(())
        },
        |seen| matches!(seen, Ok((Seen::Shown, _))),
    );
    // ignored: a look that could not be run is reported by `Background`, once per streak.
    spawned.is_ok()
}

/// A look at the screen `pane_id` has now, for the given `harness_id`.
pub(super) fn sight_for(core: &Core, pane_id: &str, harness_id: &str) -> Option<(At, Sight)> {
    let prompt = soyeht_transcript::prompt(harness_id)?.shown?;
    let at = look::now_at(core, pane_id)?;
    let (look, within) = look::copy_of(core, pane_id, at)?;
    Some((
        at,
        Sight {
            look,
            prompt,
            within,
        },
    ))
}

/// A look at the screen `pane_id` has now, when the engine knows its harness's prompt.
pub(super) fn sight(core: &Core, pane_id: &str) -> Option<(At, Sight)> {
    let id = super::harness_of(core, pane_id)?;
    sight_for(core, pane_id, id)
}

/// Starts the looks that are due for the prompt of an interrupted turn and for waiting messages.
pub(super) fn offer(core: &mut Core) {
    inbox::offer(core);
    let now = core.now_ms();
    let due: Vec<String> = core
        .rendered_views()
        .screens
        .iter()
        .filter(|(_, screen)| screen.rest.is_some_and(|rest| rest.next.is_over(now)))
        .map(|(pane, _)| pane.clone())
        .collect();
    for pane_id in due {
        let Some(screen) = core.rendered_views_mut().screens.get_mut(&pane_id) else {
            continue;
        };
        screen.rest = screen.rest.filter(|rest| rest.left > 1).map(|rest| Rest {
            next: Pause::new(now, look::LOOK_AFTER_MS),
            left: rest.left - 1,
        });
        let changes = screen.changes;
        let Some((at, sight)) = sight(core, &pane_id) else {
            continue;
        };
        let pane = pane_id.clone();
        look_for_rest(
            core,
            format!("view.rest:{pane_id}"),
            sight,
            move |core, seen, _| {
                if seen == Seen::Shown {
                    rested(core, &pane, at, changes);
                }
            },
        );
    }
}

/// The screen a look read `at` showed the empty prompt: the harness is back at it, unless the pane
/// wrote or anything was told or typed meanwhile.
fn rested(core: &mut Core, pane_id: &str, at: At, changes: u64) {
    if look::now_at(core, pane_id) != Some(at) {
        return;
    }
    let same = current(core, pane_id).filter(|screen| screen.changes == changes);
    if let Some(terminal) = same.map(|screen| screen.terminal.clone()) {
        change(core, &terminal, |screen| {
            screen.idle = true;
            screen.left = false;
        });
        inbox::try_type(core, pane_id);
    }
}

/// A harness nothing had been told of shows its prompt at rest.
pub(super) fn found_at_prompt(core: &mut Core, terminal: &TerminalInstance) {
    change(core, terminal, |screen| {
        screen.started = true;
        screen.idle = true;
    });
    inbox::try_type(core, &terminal.pane_id);
}

/// When the tick must run for the looks after an interrupt and for waiting messages.
pub(super) fn dues(core: &Core, next: &mut Next, now: i64) {
    inbox::dues(core, next, now);
    for screen in core.rendered_views().screens.values() {
        if let Some(rest) = screen.rest {
            rest.next.due(next, now);
        }
    }
}

/// Lets go of what was known of the processes that are gone.
pub(super) fn forget_stale(core: &mut Core) {
    inbox::forget_stale(core);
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

/// The process Soyeht started a harness in for `pane_id`, so with its hooks, as the engine stored
/// it, when every release of that harness that the view shows tells its dialog (the clients'
/// `renderedDialogHarnesses`). A harness a person started and wired by hand may tell its session
/// and no dialog.
pub(super) fn started_by_soyeht(core: &Core, pane_id: &str) -> Option<TerminalInstance> {
    let session = core.terminal_harnesses.get(pane_id)?;
    let started = TerminalInstance {
        pane_id: pane_id.to_owned(),
        instance_key: session.spawn.instance_key.clone(),
        generation: session.spawn.generation,
    };
    let id = super::harness_of(core, pane_id);
    let told = require_current(&core.panes, &started).is_ok()
        && id == session.harness.id()
        && id
            .and_then(soyeht_transcript::harness)
            // A message waits for any of its questions, answered on the phone or not.
            .is_some_and(|harness| harness.dialog.reports_every_question());
    told.then_some(started)
}

/// Whether the engine is told of the dialogs of the harness `pane_id` runs.
fn reports_questions(core: &Core, pane_id: &str) -> bool {
    started_by_soyeht(core, pane_id).is_some()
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

/// Whether the harness of `pane_id` is past its start and waits at its prompt now.
pub(crate) fn waits_at_prompt(core: &Core, pane_id: &str) -> bool {
    gates(core, pane_id) == (true, true, true)
        && inbox::quiet(core, pane_id)
        && core
            .panes
            .get(pane_id)
            .is_some_and(|running| running.stored.pane.state != PaneState::Dead)
}

fn busy() -> errors::Error {
    errors::harness_busy("The harness is not known to wait at its prompt")
}

fn no_prompt() -> errors::Error {
    errors::terminal_only("The pane's screen does not show the harness's input prompt")
}

fn unread() -> errors::Error {
    errors::pane_busy("The pane's screen could not be read; try again")
}

/// Whether the input prompt seen takes a message now.
fn free(core: &mut Core, pane_id: &str, prompt: &Prompted, require_bare: bool) -> Result<()> {
    if left(core, pane_id) {
        if !prompt.bare {
            return Err(errors::input_left(
                "A message that was not sent may still be in the input line",
            ));
        }
        set_left(core, pane_id, None);
        if !current(core, pane_id).is_some_and(|screen| screen.idle) {
            look_until_at_rest(core, pane_id);
            return Err(busy());
        }
    }
    // The hooks say the harness waits and the screen says a turn runs: the screen wins.
    if prompt.working {
        look_until_at_rest(core, pane_id);
        return Err(busy());
    }
    if require_bare && !prompt.bare {
        return Err(busy());
    }
    prompt.takes.then_some(()).ok_or_else(no_prompt)
}

/// `pane.view.say`.
pub(crate) fn say(core: &mut Core, connection: &str, params: &Value) -> Result<Outcome> {
    let target = Target::Say(Said {
        connection: connection.to_owned(),
        params: model::typed_params(params)?,
        fingerprint: crate::auth::call_fingerprint(method::PANE_VIEW_SAY, params),
    });
    if let Some(told) = target.told_before(core)? {
        return Ok(Outcome::Reply(told));
    }
    target.allowed(core)?;
    look_then_paste(core, target, look::ANSWER_LOOKS)
}

/// Starts typing a stored terminal message through the same machine as `pane.view.say`.
fn start_stored(core: &mut Core, stored: Stored) -> Result<Outcome> {
    let target = Target::Stored(stored);
    target.allowed(core)?;
    look_then_paste(core, target, look::ANSWER_LOOKS)
}

/// Looks at the screen off the lock, then pastes the message, everything checked again under the
/// hold of the lock that takes the input's place in the order of the pane.
fn look_then_paste(core: &mut Core, target: Target, looks: u8) -> Result<Outcome> {
    let (at, sight) = target.sight(core).ok_or_else(no_prompt)?;
    let message = rendered_input::message(target.text()).unwrap_or_default();
    Ok(Outcome::Offload(Offload::new(
        SCREEN_TIMEOUT,
        look::ANSWER_DEADLINE,
        move || Ok(sight.prompted(&message)),
        move |core, looked| {
            // The work has no failure of its own: this is its deadline passed.
            let looked = looked.unwrap_or(Looked::GaveUp(GaveUp::TooSlow));
            if let Some(told) = target.told_before(core)? {
                return Ok(Outcome::Reply(told));
            }
            let paste_of = target.allowed(core)?;
            // Output arrived while it looked: what it saw may be gone.
            if look::now_at(core, target.pane_id()) != Some(at) {
                return if looks > 1 {
                    look_then_paste(core, target, looks - 1)
                } else {
                    Err(unread())
                };
            }
            let prompt = match looked {
                Looked::Prompt(prompt) => prompt,
                Looked::NoPrompt | Looked::GaveUp(GaveUp::TooLarge) => return Err(no_prompt()),
                Looked::GaveUp(GaveUp::TooSlow) => return Err(unread()),
            };
            free(
                core,
                target.pane_id(),
                &prompt,
                target.stored_id().is_some(),
            )?;
            paste(core, target, paste_of, (at, prompt.input))
        },
    )))
}

/// Writes the paste of a message that was checked under this same hold of the lock.
fn paste(
    core: &mut Core,
    target: Target,
    paste: String,
    (at, input): (At, Vec<String>),
) -> Result<Outcome> {
    let pane_id = target.pane_id().to_owned();
    let stored_id = target.stored_id().map(str::to_owned);
    let expected_pid = target.expected_pid();
    let message = match &target {
        Target::Say(said) => core.begin_message(
            &said.connection,
            &pane_id,
            &paste,
            (
                said.params.idempotency_key.clone(),
                said.fingerprint.clone(),
            ),
        )?,
        Target::Stored(stored) => {
            let id = stored.id.clone();
            let pane = pane_id.clone();
            match core.begin_stored_message(&pane_id, &paste, expected_pid, |core, op_key| {
                inbox::mark_typing(core, &pane, &id, op_key)
            })? {
                Some(message) => message,
                None => return Ok(Outcome::Reply(Value::Null)),
            }
        }
    };
    // Counted with this message's own input: whatever comes after it holds the Enter back.
    let seen = SeenMark {
        screen_changes: current(core, &pane_id).map(|screen| screen.changes),
        inputs: inbox::by_hand::input_count(core, &pane_id),
    };
    let pauses = [
        core.hooks.view_say_before_paste(),
        core.hooks.view_say_after_paste(),
    ];
    let text = rendered_input::message(target.text()).unwrap_or_default();
    let before = Before { at, input };
    let screen_seen = seen.screen_changes;
    let terminal = inbox::instance_of(core, &pane_id);
    Ok(message.type_then_check(
        paste.into_bytes(),
        RENDERED_INPUT_SUBMIT,
        pauses,
        move |core, reached| {
            let reached = reached != Reached::Nothing;
            if reached && terminal.is_some() {
                set_left(core, &pane_id, terminal.as_ref());
            }
            // Nothing reached the terminal: the screen is what it was.
            let same = current(core, &pane_id).filter(|screen| Some(screen.changes) == screen_seen);
            if let Some(terminal) = same.map(|screen| screen.terminal.clone())
                && !reached
            {
                change(core, &terminal, |screen| screen.idle = true);
            }
            if !reached && let Some(id) = stored_id {
                inbox::revert_to_queued(core, &pane_id, &id)?;
            }
            Ok(())
        },
        move |core, pasted| {
            let since_ms = core.now_ms();
            Entering {
                target,
                message: text,
                seen,
                before,
                pasted,
                looks: 0,
                since_ms,
            }
            .look(core)
        },
    ))
}
