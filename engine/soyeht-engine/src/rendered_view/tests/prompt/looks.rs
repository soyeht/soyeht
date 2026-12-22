//! The looks at the screen run off the lock: what arrives while one runs, and a grid too large to
//! replay.

use super::*;
use crate::{
    dispatch::Outcome,
    rendered_view::look::{Looks, Seen, looked, question},
};
use std::time::Duration;

/// The pane writes its dialog again: what was seen before says nothing of the screen now.
fn redraw(rig: &mut Rig, line: &str) {
    draw(rig, CLAUDE, line);
}

/// Answers the question as the server does: each look runs, `meanwhile` happens, and its result
/// is applied, until there is a reply.
fn answer_while(rig: &mut Rig, item: &str, mut meanwhile: impl FnMut(&mut Rig)) -> Result<Value> {
    let request = json!({"jsonrpc":"2.0","id":3,"method":"pane.view.answer","params":{
        "paneId": rig.pane, "itemId": item, "optionId": "1", "idempotencyKey": "a-1"}});
    let connection = rig.connection.clone();
    let mut outcome = rig.core.dispatch(&connection, request)?;
    loop {
        match outcome {
            Outcome::Reply(value) => return Ok(value),
            Outcome::Offload(offload) => {
                let (_, work, _) = offload.into_parts();
                let apply = work();
                meanwhile(rig);
                outcome = apply(&mut rig.core)?;
            }
            _ => panic!("pane.view.answer gave neither a reply nor work"),
        }
    }
}

/// A question whose answers are offered, on a screen written again since.
fn offered_and_redrawn() -> (Rig, String) {
    let (mut rig, hook) = pane_of(CLAUDE);
    ask_about(&mut rig, &hook, "Bash");
    let id = id_of(&last_item(&mut rig));
    redraw(&mut rig, "touch ./probe-file");
    (rig, id)
}

/// The key went on to the supervisor, which this rig has none of: the screen let it through.
const SENT: ErrorKind = ErrorKind::PtydUnavailable;

#[test]
fn an_answer_looks_again_when_the_pane_wrote_while_it_looked() {
    // The line the dialog shows after the first look, and what the answer then gets.
    for (line, got) in [
        ("touch ./probe-file", SENT),
        ("touch ./probe-else", ErrorKind::StaleReference),
    ] {
        let (mut rig, id) = offered_and_redrawn();
        let mut looks = 0;
        let answered = answer_while(&mut rig, &id, |rig| {
            looks += 1;
            if looks == 1 {
                redraw(rig, line);
            }
        });
        assert_eq!((kind_of(answered), looks), (got, 2), "{line}");
    }
}

#[test]
fn an_answer_whose_screen_never_holds_still_can_be_tried_again() {
    let (mut rig, id) = offered_and_redrawn();
    let refused = answer_while(&mut rig, &id, |rig| redraw(rig, "touch ./probe-file"));
    assert_eq!(kind_of(refused), ErrorKind::PaneBusy);
    // The question is still held.
    assert_eq!(kind_of(answer_while(&mut rig, &id, |_| {})), SENT);
}

#[test]
fn a_pane_too_large_to_replay_offers_nothing_until_it_is_smaller() {
    let (mut rig, hook) = pane_of(CLAUDE);
    let resize = |rig: &mut Rig, rows, cols| {
        let pane = &mut rig.core.panes.get_mut(&rig.pane).unwrap().stored.pane;
        let before = (pane.rows, pane.cols);
        (pane.rows, pane.cols) = (rows, cols);
        before
    };
    let (rows, cols) = resize(&mut rig, 400, 300);
    ask_about(&mut rig, &hook, "Bash");
    assert!(offered(&mut rig).is_empty());
    resize(&mut rig, rows, cols);
    wait_out(&mut rig);
    assert_eq!(offered(&mut rig), ["1", "\u{1b}"]);
}

/// A question whose dialog is on the screen and was not looked at: the rig and the item's id.
fn not_yet_looked_at() -> (Rig, String) {
    let (mut rig, hook) = pane_of(CLAUDE);
    draw(&mut rig, CLAUDE, "touch ./probe-file");
    tell_ask(&mut rig, &hook, asked(CLAUDE, "Bash"));
    let id = id_of(&last_item(&mut rig));
    (rig, id)
}

/// Whether the log was not yet told that the dialog was not seen, for `reason`.
fn untold(rig: &mut Rig, reason: &str) -> bool {
    rig.core.rendered_views().unseen.fail(CLAUDE, reason)
}

#[test]
fn a_quiet_pane_whose_dialog_is_not_seen_says_so_in_the_log_once() {
    let (mut rig, hook) = pane_of(CLAUDE);
    draw(&mut rig, CLAUDE, "touch ./probe-else");
    tell_ask(&mut rig, &hook, asked(CLAUDE, "Bash"));
    // One look: the pane writes nothing more, and the looks due after it count too.
    wait_out(&mut rig);
    assert!(!untold(&mut rig, "not-shown"), "the log was told");
    // The dialog seen ends the streak.
    draw(&mut rig, CLAUDE, "touch ./probe-file");
    wait_out(&mut rig);
    assert_eq!(offered(&mut rig), ["1", "\u{1b}"]);
    assert!(untold(&mut rig, "not-shown"));
}

/// The looks for the question the pane holds.
fn looks(rig: &mut Rig) -> &mut Looks {
    let pane = rig.pane.clone();
    &mut rig
        .core
        .rendered_views_mut()
        .prompts
        .get_mut(&pane)
        .unwrap()
        .looks
}

#[test]
fn a_look_that_runs_out_of_time_waits_longer_each_time_and_stops_at_the_same_output() {
    let (mut rig, _) = not_yet_looked_at();
    // No time: every replay of more than one slice gives up.
    looks(&mut rig).within = Duration::ZERO;
    let mut times = Vec::new();
    for step in 1..=80 {
        let before = looks(&mut rig).slow;
        rig.advance(250);
        advance(&mut rig.core).unwrap();
        if looks(&mut rig).slow != before {
            times.push(step * 250);
        }
    }
    assert_eq!(
        times,
        [750, 2_250, 5_250],
        "milliseconds after the question"
    );
    assert!(!untold(&mut rig, "too-slow"), "the log was told");
    // New output is looked at again, once per wait, which no longer doubles.
    draw(&mut rig, CLAUDE, "touch ./probe-file");
    wait_out(&mut rig);
    assert_eq!(looks(&mut rig).slow, 4);
    // With time again, the next output shows the dialog.
    looks(&mut rig).within = Duration::from_secs(1);
    draw(&mut rig, CLAUDE, "touch ./probe-file");
    wait_out(&mut rig);
    wait_out(&mut rig);
    assert_eq!(offered(&mut rig), ["1", "\u{1b}"]);
}

#[test]
fn what_a_look_saw_of_another_question_or_of_older_output_offers_nothing() {
    let (mut rig, id) = not_yet_looked_at();
    let pane = rig.pane.clone();
    let (older, ..) = question(&rig.core, &pane).unwrap();
    draw(&mut rig, CLAUDE, "touch ./probe-file");
    let (now, ..) = question(&rig.core, &pane).unwrap();
    for (of, at) in [("ask-of-another", now), (id.as_str(), older)] {
        looked(&mut rig.core, &pane, of, at, Seen::Shown).unwrap();
        assert!(offered(&mut rig).is_empty(), "{of}");
    }
    looked(&mut rig.core, &pane, &id, now, Seen::Shown).unwrap();
    assert_eq!(offered(&mut rig), ["1", "\u{1b}"]);
}

#[test]
fn what_a_look_saw_of_a_process_that_is_gone_offers_nothing() {
    let (mut rig, id) = not_yet_looked_at();
    let pane = rig.pane.clone();
    let (at, ..) = question(&rig.core, &pane).unwrap();
    // A harness switch: another process of the pane, and no output of it yet.
    rig.core
        .panes
        .get_mut(&pane)
        .unwrap()
        .stored
        .pane
        .generation += 1;
    looked(&mut rig.core, &pane, &id, at, Seen::Shown).unwrap();
    assert!(rig.core.rendered_views().prompts[&pane].looks.waiting());
}
