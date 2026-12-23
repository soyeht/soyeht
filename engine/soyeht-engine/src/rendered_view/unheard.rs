//! A harness the engine found running when it started (contract 28, section 5). Nothing it was
//! told before is left, and a harness that waits at its prompt runs no hook to say so: the screen
//! says it, as it does after an interrupt. Only the harnesses the engine stored as its own, in the
//! process they had, and only while their view is read.

use super::look::{self, At, Seen};
use super::say;
use crate::{core::Core, model::TerminalInstance, pane_binding::require_current, tick_due::Next};
use soyeht_protocol::{PaneState, limits::RENDERED_VIEW_WATCH_SEC};
use soyeht_transcript::ShownPrompt;

/// One such harness, until a hook or its screen says where it is.
pub(super) struct Unheard {
    terminal: TerminalInstance,
    /// The output and size last seen, and since when they have stood.
    at: Option<At>,
    since_ms: i64,
    /// The screen last looked at: one is looked at once.
    looked: Option<At>,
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
    };
    core.rendered_views_mut()
        .unheard
        .insert(pane_id.to_owned(), unheard);
}

fn watched(core: &Core, pane_id: &str, now: i64) -> bool {
    core.rendered_views()
        .entries
        .get(pane_id)
        .is_some_and(|entry| now - entry.last_read_ms < (RENDERED_VIEW_WATCH_SEC as i64) * 1000)
}

/// The output and size of the pane, once what the supervisor holds of it is on the screen: after a
/// restart the recorded screen may be an old one.
fn read_at(core: &Core, pane_id: &str) -> Option<At> {
    core.screen_is_read(pane_id)
        .then(|| look::now_at(core, pane_id))
        .flatten()
}

/// Looks at the screens that have stood still long enough to be read as the harness leaves them.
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
        let at = read_at(core, &pane_id);
        let looks = watched(core, &pane_id, now);
        let Some(unheard) = core.rendered_views_mut().unheard.get_mut(&pane_id) else {
            continue;
        };
        if unheard.at != at {
            (unheard.at, unheard.since_ms) = (at, now);
        } else if looks
            && at.is_some()
            && unheard.looked != at
            && now >= unheard.since_ms + look::LOOK_AFTER_MS
        {
            unheard.looked = at;
            look_at(core, pane_id);
        }
    }
}

fn look_at(core: &mut Core, pane_id: String) {
    let Some((at, sight)) = say::sight(core, &pane_id) else {
        return;
    };
    let pane = pane_id.clone();
    let told = say::told_of(core, &pane_id);
    let spawned = core.spawn_prompt_background(
        format!("view.start:{pane_id}"),
        move || Ok(sight.read(ShownPrompt::rests)),
        move |core, seen| {
            if seen? == Seen::Shown {
                at_rest(core, &pane, at, told);
            }
            Ok(())
        },
        |seen| matches!(seen, Ok(Seen::Shown)),
    );
    // ignored: a look that could not be run is reported by `Background`, once per streak.
    let _ = spawned;
}

/// The screen read `at` showed the empty prompt and no turn: the harness is past its start and
/// waits there, unless the pane wrote or anything was told or typed meanwhile.
fn at_rest(core: &mut Core, pane_id: &str, at: At, told: u64) {
    if read_at(core, pane_id) != Some(at) || say::told_of(core, pane_id) != told {
        return;
    }
    if let Some(unheard) = core.rendered_views_mut().unheard.remove(pane_id) {
        say::found_at_prompt(core, &unheard.terminal);
    }
}

/// When the tick must run for these looks.
pub(super) fn dues(core: &Core, next: &mut Next, now: i64) {
    for (pane_id, unheard) in &core.rendered_views().unheard {
        if unheard.at.is_some() && unheard.looked != unheard.at && watched(core, pane_id, now) {
            next.at_ms(now, unheard.since_ms + look::LOOK_AFTER_MS);
        }
    }
}
