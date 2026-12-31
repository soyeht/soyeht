//! A harness the engine found running when it started (contract 28, section 5). Nothing it was
//! told before is left, and a harness that waits at its prompt runs no hook to say so: the screen
//! says it, as it does after an interrupt. Only the harnesses the engine stored as its own, in the
//! process they had, and only while their view is read.

use super::look::{self, At, Seen};
use super::say;
use crate::{
    core::Core,
    model::TerminalInstance,
    pane_binding::require_current,
    screen::GaveUp,
    streak,
    streak::Streak,
    tick_due::{Next, within_ms},
};
use soyeht_platform::log;
use soyeht_protocol::{PaneState, limits::RENDERED_VIEW_WATCH_SEC};
use std::{sync::Mutex, time::Duration};

/// The screens found running that could not be looked at, so one that stays so is logged once.
static UNLOOKED: Mutex<Streak> = Mutex::new(Streak::once());

/// One such harness, until a hook or its screen says where it is.
pub(super) struct Unheard {
    terminal: TerminalInstance,
    /// The output and size last seen, and since when they have stood.
    at: Option<At>,
    since_ms: i64,
    /// The screen being looked at, or one that is not looked at again: not the prompt at rest, too
    /// large, or too slow to replay too many times.
    looked: Option<At>,
    /// The looks in a row that ran out of time.
    slow: u8,
}

/// The engine started and found `pane_id`'s process running a harness it had started.
pub(crate) fn found(core: &mut Core, pane_id: &str) {
    let Some(terminal) = say::started_by_soyeht(core, pane_id) else {
        return;
    };
    let unheard = Unheard {
        terminal,
        at: None,
        since_ms: 0,
        looked: None,
        slow: 0,
    };
    core.rendered_views_mut()
        .unheard
        .insert(pane_id.to_owned(), unheard);
}

fn watched(core: &Core, pane_id: &str, now: i64) -> bool {
    say::inbox::has_waiting(core, pane_id)
        || core
            .rendered_views()
            .entries
            .get(pane_id)
            .is_some_and(|entry| now - entry.last_read_ms < (RENDERED_VIEW_WATCH_SEC as i64) * 1000)
}

/// Somebody typed into the pane: what its screen showed so far says nothing of what the key did.
pub(super) fn touched(core: &mut Core, pane_id: &str) {
    if core.rendered_views().unheard.contains_key(pane_id)
        && let Some(unheard) = core.rendered_views_mut().unheard.get_mut(pane_id)
    {
        (unheard.at, unheard.since_ms, unheard.looked) = (None, 0, None);
    }
}

/// Looks at the screens that have stood still long enough to be read as the harness leaves them,
/// once what the supervisor holds of them is on the screen: after a restart the recorded screen
/// may be an old one.
pub(super) fn offer(core: &mut Core) {
    let now = core.now_ms();
    let panes: Vec<String> = core.rendered_views().unheard.keys().cloned().collect();
    for pane_id in panes {
        let current = core
            .rendered_views()
            .unheard
            .get(&pane_id)
            .is_some_and(|unheard| require_current(&core.panes, &unheard.terminal).is_ok())
            && core
                .panes
                .get(&pane_id)
                .is_some_and(|running| running.stored.pane.state != PaneState::Dead);
        // A hook that spoke of its turn says more than the screen.
        if !current || say::gates(core, &pane_id).1 {
            core.rendered_views_mut().unheard.remove(&pane_id);
            continue;
        }
        let at = look::now_at(core, &pane_id);
        let looks = watched(core, &pane_id, now)
            && core.screen_is_read(&pane_id)
            && look::rests_until(core, &pane_id, now).is_none();
        let Some(unheard) = core.rendered_views_mut().unheard.get_mut(&pane_id) else {
            continue;
        };
        if unheard.at != at {
            (unheard.at, unheard.since_ms, unheard.looked) = (at, now, None);
        } else if looks
            && at.is_some()
            && unheard.looked != at
            && !within_ms(now, unheard.since_ms, look::LOOK_AFTER_MS)
        {
            unheard.looked = at;
            if !look_at(core, pane_id.clone())
                && let Some(unheard) = core.rendered_views_mut().unheard.get_mut(&pane_id)
            {
                // It could not be run: the screen is looked at again after the same rest.
                (unheard.since_ms, unheard.looked) = (now, None);
            }
        }
    }
}

fn look_at(core: &mut Core, pane_id: String) -> bool {
    let Some((at, sight)) = say::sight(core, &pane_id) else {
        return true;
    };
    let pane = pane_id.clone();
    let told = say::told_of(core, &pane_id);
    say::look_for_rest(
        core,
        format!("view.start:{pane_id}"),
        sight,
        move |core, seen, took| {
            looked(core, &pane, at, told, seen, took);
        },
    )
}

/// A look at the screen `at` ended. The harness is past its start and waits at its prompt when the
/// screen showed that and nothing happened since. The same screen is looked at again when the
/// look ran out of time, something was told meanwhile or output was not read yet when it ended,
/// with the rest and the bound of the looks for a question; one too large is not.
fn looked(core: &mut Core, pane_id: &str, at: At, told: u64, seen: Seen, took: Duration) {
    let Some(unheard) = core.rendered_views_mut().unheard.get_mut(pane_id) else {
        return;
    };
    let wait = look::slowed(&mut unheard.slow, seen);
    let slow = unheard.slow;
    look::rest(core, pane_id, took, wait);
    let stands = core
        .rendered_views()
        .unheard
        .get(pane_id)
        .is_some_and(|unheard| unheard.looked == Some(at))
        && look::now_at(core, pane_id) == Some(at);
    // Output, a new size or a key: `offer` starts over from what the screen is now.
    if !stands {
        return;
    }
    let too_large = seen == Seen::GaveUp(GaveUp::TooLarge);
    if too_large || look::too_slow(slow) {
        if streak::first_failure(&UNLOOKED, seen.kind()) {
            log::event("engine.view_start_unread", &[("reason", seen.kind())]);
        }
        return;
    }
    let settled = say::told_of(core, pane_id) == told && core.screen_is_read(pane_id);
    if settled && seen == Seen::NotShown {
        return;
    }
    if settled && seen == Seen::Shown {
        streak::recovered(&UNLOOKED);
        if let Some(unheard) = core.rendered_views_mut().unheard.remove(pane_id) {
            say::found_at_prompt(core, &unheard.terminal);
        }
        return;
    }
    let now = core.now_ms();
    if let Some(unheard) = core.rendered_views_mut().unheard.get_mut(pane_id) {
        (unheard.since_ms, unheard.looked) = (now, None);
    }
}

/// When the tick must run for these looks. A screen not read yet asks for none: the read that
/// comes runs the tick.
pub(super) fn dues(core: &Core, next: &mut Next, now: i64) {
    for (pane_id, unheard) in &core.rendered_views().unheard {
        if unheard.at.is_some()
            && unheard.looked != unheard.at
            && watched(core, pane_id, now)
            && core.screen_is_read(pane_id)
        {
            match look::rests_until(core, pane_id, now) {
                Some(rested) => next.at_ms(now, rested),
                None => next.after_ms(now, Some(unheard.since_ms), look::LOOK_AFTER_MS),
            }
        }
    }
}
