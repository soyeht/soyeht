//! The looks at the screen run off the lock: what arrives while one runs, and a grid too large to
//! replay.

use super::*;
use crate::dispatch::Outcome;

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
