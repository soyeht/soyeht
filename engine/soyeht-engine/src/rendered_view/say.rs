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

use super::look::{self, At, Seen};
use crate::errors::{self, Result};
use crate::pane_binding::require_current;
use crate::{
    core::Core,
    dispatch::Outcome,
    input::Pasted,
    model,
    model::TerminalInstance,
    offload::Offload,
    screen::{GaveUp, Look},
    tick_due::Next,
};
use serde_json::Value;
use soyeht_protocol::{
    PaneState, PaneViewSayParams, RenderedViewState,
    client_policy::{RENDERED_INPUT_SUBMIT, TERMINAL_INPUT_CHUNK_BYTES},
    method, rendered_input,
};
use soyeht_transcript::ShownPrompt;
use std::time::{Duration, Instant};

/// How many times the screen is looked at for the empty prompt after an interrupt.
const REST_LOOKS: u8 = 8;
/// The waits before each further look for the pasted message, the time the harness takes to draw
/// it.
const ENTER_PAUSES_MS: [u64; 5] = [50, 100, 200, 400, 800];
/// The longest the looks for it hold the pane's input back, the Enter withheld after.
const ENTER_WITHIN_MS: i64 = 3_000;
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
    /// The looks for the empty prompt still to be taken, after an interrupt.
    rest: Option<Rest>,
    /// Counts what was told and typed, so a message half typed knows whether anything was.
    changes: u64,
}

/// The looks for the prompt of a turn that was interrupted.
#[derive(Clone, Copy)]
struct Rest {
    next_ms: i64,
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

/// Records one thing told of or typed into the process `terminal`, and tells the clients when
/// the harness's waiting at its prompt changed with it.
fn change(core: &mut Core, terminal: &TerminalInstance, told: impl FnOnce(&mut Screen)) {
    let fresh = || Screen {
        terminal: terminal.clone(),
        started: false,
        idle: false,
        left: false,
        typed_since_left: false,
        rest: None,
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
    screen.rest = None;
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
    });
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

/// Somebody typed into the pane: a draft, a menu or a prompt on its way may be on the screen now.
/// After an `interrupt` of a harness past its start, the screen is looked at to say when the
/// harness is back at its prompt, which no hook does.
pub(super) fn typed(core: &mut Core, pane_id: &str, interrupt: bool) {
    super::unheard::touched(core, pane_id);
    let next_ms = core.now_ms().saturating_add(look::LOOK_AFTER_MS);
    if let Some(terminal) = current(core, pane_id).map(|screen| screen.terminal.clone()) {
        change(core, &terminal, |screen| {
            screen.idle = false;
            screen.rest = (interrupt && screen.started).then_some(Rest {
                next_ms,
                left: REST_LOOKS,
            });
        });
    }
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
}

/// The harness is not at its prompt after all, whatever the hooks said, or is not known to be:
/// the screen is looked at to say when it is, as after an interrupt.
fn look_until_at_rest(core: &mut Core, pane_id: &str) {
    typed(core, pane_id, true);
}

fn left(core: &Core, pane_id: &str) -> bool {
    current(core, pane_id).is_some_and(|screen| screen.left)
}

/// Records whether a message the engine pasted may still be in the input line. It is not something
/// told or typed: it changes no count and announces nothing.
fn set_left(core: &mut Core, pane_id: &str, left: bool) {
    if current(core, pane_id).is_none() {
        return;
    }
    if let Some(screen) = core.rendered_views_mut().screens.get_mut(pane_id) {
        screen.left = left;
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
    /// Replays the screen and asks `shows` of its rows. Off the Core lock.
    fn read(&self, shows: fn(&ShownPrompt, &[String]) -> bool) -> Seen {
        match self.look.rows(self.within, Some(self.prompt.mark)) {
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
        let rows = match self.look.rows(self.within, Some(self.prompt.mark)) {
            Ok(rows) => rows,
            Err(gave_up) => return Looked::GaveUp(gave_up),
        };
        let prompt = self.prompt;
        match prompt.input_holding(&rows, message) {
            Some(input) => Looked::Prompt(Prompted {
                input: input.to_vec(),
                bare: prompt.bare(&rows),
                working: prompt.works(&rows),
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
) {
    let spawned = core.spawn_prompt_background(
        job,
        move || {
            let started = Instant::now();
            Ok((sight.read(ShownPrompt::rests), started.elapsed()))
        },
        move |core, seen| {
            let (seen, took) = seen?;
            then(core, seen, took);
            Ok(())
        },
        |seen| matches!(seen, Ok((Seen::Shown, _))),
    );
    // ignored: a look that could not be run is reported by `Background`, once per streak.
    let _ = spawned;
}

/// A look at the screen `pane_id` has now, when the engine knows its harness's prompt.
pub(super) fn sight(core: &Core, pane_id: &str) -> Option<(At, Sight)> {
    let harness = super::harness_of(core, pane_id).and_then(soyeht_transcript::harness)?;
    let prompt = harness.prompt.shown?;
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

/// Starts the looks that are due for the prompt of an interrupted turn.
pub(super) fn offer(core: &mut Core) {
    let now = core.now_ms();
    let due: Vec<String> = core
        .rendered_views()
        .screens
        .iter()
        .filter(|(_, screen)| screen.rest.is_some_and(|rest| now >= rest.next_ms))
        .map(|(pane, _)| pane.clone())
        .collect();
    for pane_id in due {
        let Some(screen) = core.rendered_views_mut().screens.get_mut(&pane_id) else {
            continue;
        };
        screen.rest = screen.rest.filter(|rest| rest.left > 1).map(|rest| Rest {
            next_ms: now.saturating_add(look::LOOK_AFTER_MS),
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
    }
}

/// A harness nothing had been told of shows its prompt at rest.
pub(super) fn found_at_prompt(core: &mut Core, terminal: &TerminalInstance) {
    change(core, terminal, |screen| {
        screen.started = true;
        screen.idle = true;
    });
}

/// When the tick must run for the looks after an interrupt.
pub(super) fn dues(core: &Core, next: &mut Next, now: i64) {
    for screen in core.rendered_views().screens.values() {
        if let Some(rest) = screen.rest {
            next.at_ms(now, rest.next_ms);
        }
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

/// The process Soyeht started a harness in for `pane_id`, so with its hooks, as the engine stored
/// it, when every release of that harness that the view shows tells its dialog (the clients'
/// `renderedDialogHarnesses`). A harness a person started and wired by hand may tell its session
/// and no dialog. Never where nothing may be typed unseen.
pub(super) fn started_by_soyeht(core: &Core, pane_id: &str) -> Option<TerminalInstance> {
    if !types_messages(cfg!(windows)) {
        return None;
    }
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

/// Whether the engine types messages at all. Not on Windows: a pseudo console has no foreground
/// group to say who reads it, `cmd.exe` knows no paste markers, and the screens of the prompts
/// were not read there (ADR 0165, rule 4).
pub(super) const fn types_messages(windows: bool) -> bool {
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

/// A `pane.view.say` on its way.
struct Said {
    connection: String,
    params: PaneViewSayParams,
    fingerprint: String,
}

impl Said {
    /// What the first try of the message was answered with, when this is another.
    fn told_before(&self, core: &Core) -> Result<Option<Value>> {
        core.typed_before(
            &self.connection,
            &self.params.idempotency_key,
            &self.fingerprint,
        )
    }
}

/// The paste of the message, when all the engine was told allows typing it. A pane that may hold a
/// message left in its input line is not refused as busy here: only its screen can tell.
fn allowed(core: &Core, said: &PaneViewSayParams) -> Result<String> {
    check(core, said)?;
    let waits = current(core, &said.pane_id).is_some_and(|screen| screen.idle);
    if !waits && !left(core, &said.pane_id) {
        return Err(busy());
    }
    let paste = rendered_input::paste(&said.text)
        .ok_or_else(|| errors::invalid("There is no message to type"))?;
    if paste.len() + RENDERED_INPUT_SUBMIT.len() > TERMINAL_INPUT_CHUNK_BYTES {
        return Err(errors::invalid("The message is longer than one input"));
    }
    Ok(paste)
}

fn busy() -> errors::Error {
    errors::harness_busy("The harness is not known to wait at its prompt")
}

fn no_prompt() -> errors::Error {
    errors::terminal_only("The pane's screen does not show the harness's input prompt")
}

fn not_drawn() -> errors::Error {
    errors::terminal_only("The pane's screen does not show the message in the input line")
}

fn unread() -> errors::Error {
    errors::pane_busy("The pane's screen could not be read; try again")
}

/// Whether the input prompt seen takes a message now.
fn free(core: &mut Core, pane_id: &str, prompt: &Prompted) -> Result<()> {
    if left(core, pane_id) {
        if !prompt.bare {
            return Err(errors::input_left(
                "A message that was not sent may still be in the input line",
            ));
        }
        set_left(core, pane_id, false);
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
    prompt.takes.then_some(()).ok_or_else(no_prompt)
}

/// `pane.view.say`.
pub(crate) fn say(core: &mut Core, connection: &str, params: &Value) -> Result<Outcome> {
    let said = Said {
        connection: connection.to_owned(),
        params: model::typed_params(params)?,
        fingerprint: crate::auth::call_fingerprint(method::PANE_VIEW_SAY, params),
    };
    if let Some(told) = said.told_before(core)? {
        return Ok(Outcome::Reply(told));
    }
    allowed(core, &said.params)?;
    look_then_paste(core, said, look::ANSWER_LOOKS)
}

/// Looks at the screen off the lock, then pastes the message, everything checked again under the
/// hold of the lock that takes the input's place in the order of the pane.
fn look_then_paste(core: &mut Core, said: Said, looks: u8) -> Result<Outcome> {
    let (at, sight) = sight(core, &said.params.pane_id).ok_or_else(no_prompt)?;
    let message = rendered_input::message(&said.params.text).unwrap_or_default();
    Ok(Outcome::Offload(Offload::new(
        SCREEN_TIMEOUT,
        look::ANSWER_DEADLINE,
        move || Ok(sight.prompted(&message)),
        move |core, looked| {
            // The work has no failure of its own: this is its deadline passed.
            let looked = looked.unwrap_or(Looked::GaveUp(GaveUp::TooSlow));
            if let Some(told) = said.told_before(core)? {
                return Ok(Outcome::Reply(told));
            }
            let paste_of = allowed(core, &said.params)?;
            // Output arrived while it looked: what it saw may be gone.
            if look::now_at(core, &said.params.pane_id) != Some(at) {
                return if looks > 1 {
                    look_then_paste(core, said, looks - 1)
                } else {
                    Err(unread())
                };
            }
            let prompt = match looked {
                Looked::Prompt(prompt) => prompt,
                Looked::NoPrompt | Looked::GaveUp(GaveUp::TooLarge) => return Err(no_prompt()),
                Looked::GaveUp(GaveUp::TooSlow) => return Err(unread()),
            };
            free(core, &said.params.pane_id, &prompt)?;
            paste(core, said, paste_of, (at, prompt.input))
        },
    )))
}

/// The screen as it was when the message was pasted into it: what shows that the harness drew the
/// paste since.
struct Before {
    at: At,
    input: Vec<String>,
}

/// A message pasted, whose Enter is still to be written or withheld.
struct Entering {
    params: PaneViewSayParams,
    message: String,
    /// What was told and typed, this message's own input included.
    seen: Option<u64>,
    before: Before,
    pasted: Pasted,
    looks: usize,
    until_ms: i64,
}

/// Writes the paste of a message that was checked under this same hold of the lock.
fn paste(
    core: &mut Core,
    said: Said,
    paste: String,
    (at, input): (At, Vec<String>),
) -> Result<Outcome> {
    let message = core.begin_message(
        &said.connection,
        &said.params.pane_id,
        &paste,
        (
            said.params.idempotency_key.clone(),
            said.fingerprint.clone(),
        ),
    )?;
    // Counted with this message's own input: whatever comes after it holds the Enter back.
    let seen = current(core, &said.params.pane_id).map(|screen| screen.changes);
    let pauses = [
        core.hooks.view_say_before_paste(),
        core.hooks.view_say_after_paste(),
    ];
    let pane_id = said.params.pane_id.clone();
    let text = rendered_input::message(&said.params.text).unwrap_or_default();
    let before = Before { at, input };
    Ok(message.type_then_check(
        paste.into_bytes(),
        RENDERED_INPUT_SUBMIT,
        pauses,
        move |core, reached| {
            set_left(core, &pane_id, reached);
            // Nothing reached the terminal: the screen is what it was.
            let same = current(core, &pane_id).filter(|screen| Some(screen.changes) == seen);
            if let Some(terminal) = same.map(|screen| screen.terminal.clone())
                && !reached
            {
                change(core, &terminal, |screen| screen.idle = true);
            }
            Ok(())
        },
        move |core, pasted| {
            let until_ms = core.now_ms().saturating_add(ENTER_WITHIN_MS);
            Entering {
                params: said.params,
                message: text,
                seen,
                before,
                pasted,
                looks: 0,
                until_ms,
            }
            .look(core)
        },
    ))
}

/// Why the Enter may not follow the paste, when something told or typed says so.
fn undisturbed(core: &Core, said: &PaneViewSayParams, seen: Option<u64>) -> Result<()> {
    check(core, said)?;
    (current(core, &said.pane_id).map(|screen| screen.changes) == seen)
        .then_some(())
        .ok_or_else(|| {
            errors::harness_busy("Something reached the harness while the message was typed")
        })
}

impl Entering {
    /// The second check, before the Enter: what the engine was told, and the screen again.
    fn look(self, core: &mut Core) -> Result<Outcome> {
        if let Err(error) = undisturbed(core, &self.params, self.seen) {
            return self.pasted.withhold(core, &error);
        }
        let Some((at, sight)) = sight(core, &self.params.pane_id) else {
            return self.pasted.withhold(core, &no_prompt());
        };
        let left_ms = u64::try_from(self.until_ms.saturating_sub(core.now_ms())).unwrap_or(0);
        let message = self.message.clone();
        Ok(Outcome::Offload(Offload::new(
            SCREEN_TIMEOUT,
            look::ANSWER_DEADLINE.min(Duration::from_millis(left_ms)),
            move || Ok(sight.prompted(&message)),
            move |core, looked| {
                let looked = looked.unwrap_or(Looked::GaveUp(GaveUp::TooSlow));
                self.judge(core, at, looked)
            },
        )))
    }

    /// Writes the Enter when nothing was told or typed, the screen looked at is still the one the
    /// pane has and it shows the message the harness drew into its input line. From this hold of
    /// the lock to the write, nothing is looked at again.
    fn judge(self, core: &mut Core, at: At, looked: Looked) -> Result<Outcome> {
        // What was told says more than what was not seen on the screen.
        if let Err(error) = undisturbed(core, &self.params, self.seen) {
            return self.pasted.withhold(core, &error);
        }
        if look::now_at(core, &self.params.pane_id) != Some(at) {
            return self.again(core, unread);
        }
        let prompt = match looked {
            Looked::Prompt(prompt) => prompt,
            // The harness draws the paste as it is looked at: what shows no prompt is looked at
            // again.
            Looked::NoPrompt => return self.again(core, no_prompt),
            Looked::GaveUp(GaveUp::TooSlow) => return self.again(core, unread),
            Looked::GaveUp(GaveUp::TooLarge) => return self.pasted.withhold(core, &no_prompt()),
        };
        // The pane wrote since the paste, and its input line is another than the one before.
        let drawn = at.wrote_since(self.before.at) && prompt.input != self.before.input;
        if !drawn {
            return self.again(core, not_drawn);
        }
        if !prompt.holds {
            return self.again(core, no_prompt);
        }
        let pane_id = self.params.pane_id;
        Ok(self
            .pasted
            .submit(move |core| set_left(core, &pane_id, false)))
    }

    /// Looks again after a wait, or gives the Enter up saying `why`.
    fn again(mut self, core: &mut Core, why: fn() -> errors::Error) -> Result<Outcome> {
        let pause = ENTER_PAUSES_MS.get(self.looks).copied();
        let Some(pause) = pause.filter(|_| core.now_ms() < self.until_ms) else {
            return self.pasted.withhold(core, &why());
        };
        self.looks += 1;
        let pause = Duration::from_millis(pause);
        Ok(Outcome::Offload(Offload::new(
            SCREEN_TIMEOUT,
            look::ANSWER_DEADLINE,
            move || {
                std::thread::sleep(pause);
                Ok(())
            },
            // A wait that was not taken in time is a wait over: the look checks the time itself.
            move |core, _| self.look(core),
        )))
    }
}
