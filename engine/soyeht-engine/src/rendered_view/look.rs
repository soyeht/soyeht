//! Whether a pane's screen shows the dialog of the question held (contract 28, section 7): looked
//! at off the Core lock, to offer the answers and again before the key of one is typed. A look is
//! of the output and size the pane had when it was taken, and says nothing once either changed.

use super::{prompt::Prompt, tell};
use crate::{
    core::Core,
    dispatch::Outcome,
    errors::{self, Result},
    model,
    offload::Offload,
    pane_binding::require_current,
    screen::{GaveUp, Look},
    streak::{self, Streak},
    tick_due::{Next, Pause, within_ms},
};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde_json::Value;
use soyeht_platform::log;
use soyeht_protocol::{PaneInputParams, PaneViewAnswerParams};
use soyeht_transcript::ShownDialog;
use std::{
    sync::Mutex,
    time::{Duration, Instant},
};

/// How long the answers wait after a question is told, the time for the dialog to be drawn and for
/// the hook of another question of the same reply to arrive (ADR 0194 has the measured times), and
/// the least time between two looks for it.
pub(super) const LOOK_AFTER_MS: i64 = 750;
/// After a look that took this long, a pane is not looked at again for this many times as long, so
/// the looks of one pane take at most a quarter of one background worker however it writes.
const REST_FACTOR: u32 = 3;
/// The looks that found no dialog after which the log says the harness's was not seen.
const MISSES_TOLD: u8 = 3;
/// The looks in a row that run out of time after which the same output is not looked at again and
/// the wait between looks no longer doubles.
const SLOW_LOOKS: u8 = 3;
/// How long a look replays the screen.
const LOOK_TIME: Duration = Duration::from_secs(1);
/// The whole of the look an answer waits for, with its turn on a thread.
pub(super) const ANSWER_DEADLINE: Duration = Duration::from_secs(5);
/// How many looks an answer takes while output keeps arriving as it looks.
pub(super) const ANSWER_LOOKS: u8 = 3;

/// The failures to tell the clients of offered answers, so one that repeats is logged once.
static UNTOLD: Mutex<Streak> = Mutex::new(Streak::once());
/// The answers that found the screen unreadable, so a client that retries says it once.
static UNREAD: Mutex<Streak> = Mutex::new(Streak::once());

/// The output and size of a pane at one moment: while both stand, so does what a look saw.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct At {
    through: u64,
    rows: u16,
    cols: u16,
}

impl At {
    /// Whether the pane wrote between `earlier` and this moment.
    pub(super) fn wrote_since(self, earlier: Self) -> bool {
        self.through > earlier.through
    }
}

/// What a look saw.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Seen {
    Shown,
    NotShown,
    /// It says nothing of what the screen shows.
    GaveUp(GaveUp),
}

impl Seen {
    pub(super) fn kind(self) -> &'static str {
        match self {
            Self::Shown => "shown",
            Self::NotShown => "not-shown",
            Self::GaveUp(GaveUp::TooLarge) => "too-large",
            Self::GaveUp(GaveUp::TooSlow) => "too-slow",
        }
    }
}

/// The looks for one question's dialog.
#[derive(Default)]
pub(super) struct Looks {
    /// The wait for the next look at the screen; `None` once the answers are offered, or when the
    /// question has none.
    next: Option<Pause>,
    misses: u8,
    /// The looks in a row that ran out of time.
    pub(super) slow: u8,
    last: Option<(At, Seen)>,
}

impl Looks {
    /// The looks of a question told now, whose answers wait for its dialog.
    pub(super) fn from(now_ms: i64) -> Self {
        Self {
            next: Some(Pause::new(now_ms, LOOK_AFTER_MS)),
            ..Self::default()
        }
    }

    /// Whether the answers are still to be offered.
    pub(super) fn waiting(&self) -> bool {
        self.next.is_some()
    }
}

/// What one look reads, copied under the lock.
struct Question {
    look: Look,
    dialog: &'static ShownDialog,
    line: String,
    within: Duration,
}

impl Question {
    fn seen(&self) -> Seen {
        match self.look.rows(self.within, None) {
            Ok(rows) if self.dialog.shows(&rows, &self.line) => Seen::Shown,
            Ok(_) => Seen::NotShown,
            Err(gave_up) => Seen::GaveUp(gave_up),
        }
    }
}

/// The pane's output and size now.
pub(super) fn now_at(core: &Core, pane_id: &str) -> Option<At> {
    let running = core.panes.get(pane_id)?;
    let pane = &running.stored.pane;
    Some(At {
        through: running.screen.next_offset(),
        rows: u16::try_from(pane.rows).ok()?,
        cols: u16::try_from(pane.cols).ok()?,
    })
}

/// What a look at the screen the pane had `at` then reads, copied under the lock, and the time it
/// is given.
pub(super) fn copy_of(core: &Core, pane_id: &str, at: At) -> Option<(Look, Duration)> {
    let look = core.panes.get(pane_id)?.screen.look(at.rows, at.cols);
    Some((look, core.hooks.screen_look_limit().unwrap_or(LOOK_TIME)))
}

/// The pane's output and size now, and the dialog and line of the question held on it.
pub(super) fn question(core: &Core, pane_id: &str) -> Option<(At, &'static ShownDialog, String)> {
    let prompt = core.rendered_views().prompts.get(pane_id)?;
    let at = now_at(core, pane_id)?;
    Some((at, prompt.shown?, prompt.summary.clone()))
}

fn copied(
    core: &Core,
    pane_id: &str,
    at: At,
    dialog: &'static ShownDialog,
    line: String,
) -> Option<Question> {
    let (look, within) = copy_of(core, pane_id, at)?;
    Some(Question {
        look,
        dialog,
        line,
        within,
    })
}

/// Starts a look for the questions whose answers wait and are due for one, in a pane that has
/// rested from its last. A look that found nothing is not repeated until the pane wrote or changed
/// size; one that ran out of time is, up to [`SLOW_LOOKS`] times.
pub(super) fn offer(core: &mut Core) {
    let now = core.now_ms();
    core.rendered_views_mut()
        .resting
        .retain(|_, &mut (since, span)| within_ms(now, since, span));
    let due: Vec<String> = core
        .rendered_views()
        .prompts
        .iter()
        .filter(|(_, prompt)| prompt.looks.next.is_some_and(|wait| wait.is_over(now)))
        .map(|(pane, _)| pane.clone())
        .collect();
    for pane_id in due {
        let held = question(core, &pane_id);
        let resting = core.rendered_views().resting.get(&pane_id).copied();
        let Some(prompt) = core.rendered_views_mut().prompts.get_mut(&pane_id) else {
            continue;
        };
        prompt.looks.next = Some(Pause::new(now, LOOK_AFTER_MS));
        let id = prompt.id.clone();
        let last = prompt.looks.last;
        let Some((at, dialog, line)) = held else {
            continue;
        };
        if let Some((seen_at, seen)) = last
            && seen_at == at
        {
            // The same rows would be read: the look due is another that finds no dialog.
            if seen != Seen::GaveUp(GaveUp::TooSlow) {
                missed(core, &pane_id, seen);
                continue;
            }
            if too_slow(prompt.looks.slow) {
                continue;
            }
        }
        if let Some((since, span)) = resting {
            if let Some(prompt) = core.rendered_views_mut().prompts.get_mut(&pane_id) {
                prompt.looks.next = Some(Pause::new(since, span));
            }
            continue;
        }
        let Some(question) = copied(core, &pane_id, at, dialog, line) else {
            continue;
        };
        let pane = pane_id.clone();
        let spawned = core.spawn_prompt_background(
            format!("view.look:{pane_id}"),
            move || {
                let started = Instant::now();
                Ok((question.seen(), started.elapsed()))
            },
            move |core, seen| {
                let (seen, took) = seen?;
                looked(core, &pane, &id, at, seen, took)
            },
            |seen| matches!(seen, Ok((Seen::Shown, _))),
        );
        // ignored: a look that could not be run is reported by `Background`, once per streak.
        let _ = spawned;
    }
}

/// A look, made or not needed, that found no dialog of the question held.
fn missed(core: &mut Core, pane_id: &str, seen: Seen) {
    let service = core.rendered_views_mut();
    let Some(prompt) = service.prompts.get_mut(pane_id) else {
        return;
    };
    prompt.looks.misses = prompt.looks.misses.saturating_add(1);
    if prompt.looks.misses == MISSES_TOLD && service.unseen.fail(prompt.harness, seen.kind()) {
        log::event(
            "engine.view_dialog_not_seen",
            &[("harness", prompt.harness), ("reason", seen.kind())],
        );
    }
}

/// Rests the pane after a look that `took` this long and waited `wait_ms` for no other reason:
/// [`REST_FACTOR`] times what it took, and the wait when that is longer.
pub(super) fn rest(core: &mut Core, pane_id: &str, took: Duration, wait_ms: i64) {
    let rest = core
        .hooks
        .screen_look_took(took)
        .saturating_mul(REST_FACTOR);
    let rest_ms = i64::try_from(rest.as_millis()).unwrap_or(i64::MAX);
    let now = core.now_ms();
    core.rendered_views_mut()
        .resting
        .insert(pane_id.to_owned(), (now, rest_ms.max(wait_ms)));
}

/// Until when the pane rests from its last look, if it still does at `now`.
pub(super) fn rests_until(core: &Core, pane_id: &str, now: i64) -> Option<i64> {
    let &(since, span) = core.rendered_views().resting.get(pane_id)?;
    within_ms(now, since, span).then_some(since.saturating_add(span))
}

/// Counts in `slow` the looks in a row that ran out of time, of which `seen` is the newest: how
/// long to wait before the next, which doubles up to [`SLOW_LOOKS`] times; 0 after a look that
/// did not run out.
pub(super) fn slowed(slow: &mut u8, seen: Seen) -> i64 {
    if seen != Seen::GaveUp(GaveUp::TooSlow) {
        *slow = 0;
        return 0;
    }
    *slow = slow.saturating_add(1);
    LOOK_AFTER_MS << (*slow).min(SLOW_LOOKS)
}

/// Whether `slow` looks in a row that ran out of time are as many as one screen is given.
pub(super) fn too_slow(slow: u8) -> bool {
    slow >= SLOW_LOOKS
}

/// Applies what a look for the answers saw, when it is still of the question and of the screen. The
/// pane rests for what the look took, whatever it was of.
pub(super) fn looked(
    core: &mut Core,
    pane_id: &str,
    id: &str,
    at: At,
    seen: Seen,
    took: Duration,
) -> Result<()> {
    let now = core.now_ms();
    rest(core, pane_id, took, 0);
    let now_at = question(core, pane_id).map(|(at, _, _)| at);
    let before = super::seen(core, pane_id);
    // The tick applies what a look saw before it lets go of the questions of a process that is
    // gone, and a harness switch or a close moves no output.
    let over = core
        .rendered_views()
        .prompts
        .get(pane_id)
        .is_none_or(|prompt| require_current(&core.panes, &prompt.terminal).is_err());
    let service = core.rendered_views_mut();
    let Some(prompt) = service
        .prompts
        .get_mut(pane_id)
        .filter(|prompt| prompt.id == id && prompt.looks.waiting() && !over)
    else {
        return Ok(());
    };
    // A look that ran out of time doubles the wait before the next, of this output or a newer one:
    // it holds a worker the terminal needs too.
    let wait = slowed(&mut prompt.looks.slow, seen);
    if wait > 0 {
        prompt.looks.next = Some(Pause::new(now, wait));
    }
    // Output arrived while it looked: the next look reads it.
    if now_at != Some(at) {
        return Ok(());
    }
    prompt.looks.last = Some((at, seen));
    if seen != Seen::Shown {
        missed(core, pane_id, seen);
        return Ok(());
    }
    service.unseen.succeed(prompt.harness);
    prompt.looks.next = None;
    if let Some(entry) = service.entries.get_mut(pane_id)
        && entry.view.holds_item(&prompt.id)
    {
        entry.view.apply(vec![prompt.draft()], 0, false, false);
    }
    // A client that could not be told reads the answers at its next change.
    match tell(core, pane_id, before) {
        Ok(()) => streak::recovered(&UNTOLD),
        Err(error) => {
            if streak::first_failure(&UNTOLD, &format!("{:?}", errors::kind(&error))) {
                log::failure("engine.view_offer_untold", &error);
            }
        }
    }
    Ok(())
}

/// When the tick must run for the questions whose answers wait.
pub(super) fn dues(core: &Core, next: &mut Next, now: i64) {
    for prompt in core.rendered_views().prompts.values() {
        if let Some(wait) = prompt.looks.next {
            wait.due(next, now);
        }
    }
}

/// `pane.view.answer`: types the keys of the answer chosen while its question is the one held and
/// the screen shows it.
pub(crate) fn answer(core: &mut Core, connection: &str, params: &Value) -> Result<Outcome> {
    let chosen: PaneViewAnswerParams = model::typed_params(params)?;
    answer_after(core, connection.to_owned(), chosen, ANSWER_LOOKS)
}

/// The question `chosen` answers, when it is the one held and offers that answer.
fn held<'core>(core: &'core Core, chosen: &PaneViewAnswerParams) -> Result<&'core Prompt> {
    let prompt = core
        .rendered_views()
        .prompts
        .get(&chosen.pane_id)
        .filter(|prompt| prompt.id == chosen.item_id)
        .filter(|prompt| require_current(&core.panes, &prompt.terminal).is_ok())
        .ok_or_else(|| errors::stale_reference("The question is over or is not this one"))?;
    let offered = !prompt.looks.waiting()
        && prompt
            .choices
            .iter()
            .any(|choice| choice.keys == chosen.option_id);
    if offered {
        Ok(prompt)
    } else {
        Err(errors::invalid("The question has no such answer"))
    }
}

/// Answers with what is known of the screen as it is now, looking at it off the lock when nothing
/// is, `looks` times at most.
fn answer_after(
    core: &mut Core,
    connection: String,
    chosen: PaneViewAnswerParams,
    looks: u8,
) -> Result<Outcome> {
    let last = held(core, &chosen)?.looks.last;
    let Some((at, dialog, line)) = question(core, &chosen.pane_id) else {
        return Err(not_shown());
    };
    match last.filter(|(seen_at, _)| *seen_at == at) {
        Some((_, Seen::Shown)) => return type_keys(core, &connection, chosen),
        Some((_, Seen::NotShown)) => return Err(not_shown()),
        _ => {}
    }
    let Some(question) = copied(core, &chosen.pane_id, at, dialog, line) else {
        return Err(not_shown());
    };
    Ok(Outcome::Offload(Offload::new(
        "The pane's screen could not be read in time",
        ANSWER_DEADLINE,
        move || Ok(question.seen()),
        move |core, seen| {
            // The work has no failure of its own: this is its deadline passed.
            let seen = seen.unwrap_or(Seen::GaveUp(GaveUp::TooSlow));
            held(core, &chosen)?;
            // Output arrived while it looked.
            if self::question(core, &chosen.pane_id).map(|(now, _, _)| now) != Some(at) {
                return if looks > 1 {
                    answer_after(core, connection, chosen, looks - 1)
                } else {
                    Err(errors::pane_busy(
                        "The pane's screen changed while it was read; try again",
                    ))
                };
            }
            if let Some(prompt) = core.rendered_views_mut().prompts.get_mut(&chosen.pane_id) {
                prompt.looks.last = Some((at, seen));
            }
            match seen {
                Seen::Shown => {
                    streak::recovered(&UNREAD);
                    type_keys(core, &connection, chosen)
                }
                Seen::NotShown => Err(not_shown()),
                Seen::GaveUp(_) => {
                    if streak::first_failure(&UNREAD, seen.kind()) {
                        log::event("engine.view_answer_unread", &[("reason", seen.kind())]);
                    }
                    Err(errors::pane_busy(
                        "The pane's screen could not be read; try again",
                    ))
                }
            }
        },
    )))
}

fn not_shown() -> errors::Error {
    errors::stale_reference("The pane's screen does not show this question")
}

/// Types the keys chosen. The input settles the question as it is recorded (`input_sent`), and a
/// refusal of it leaves the question held. The key of the request is the answer's own, for this
/// question: it is not a key of `pane.input` (the input would otherwise be matched against a retry
/// of this answer, which the question being over refuses as `stale_reference` before it could be
/// matched), and it is not a key a retry against another question can find.
fn type_keys(core: &mut Core, connection: &str, chosen: PaneViewAnswerParams) -> Result<Outcome> {
    let input = PaneInputParams {
        pane_id: chosen.pane_id,
        bytes: STANDARD.encode(chosen.option_id.as_bytes()),
        idempotency_key: format!("view-answer:{}:{}", chosen.item_id, chosen.idempotency_key),
    };
    core.pane_input(connection, &model::to_value(&input)?)
}
