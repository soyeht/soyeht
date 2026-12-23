//! After the engine restarts, nothing it was told is left: the screen of a harness it had started
//! says when that harness waits at its prompt (contract 28, section 5).

use super::prompt::{kind_of, show_screen};
use super::say_stand_in::{AT_PROMPT, say, started, turn_ends, with_line};
use super::*;
use crate::rendered_view::found_running;
use soyeht_protocol::ErrorKind;

const DIALOG: &str =
    include_str!("../../../../soyeht-transcript/tests/fixtures/claude/screens/command.txt");
const WORKING: &str =
    include_str!("../../../../soyeht-transcript/tests/fixtures/claude/prompts/working.txt");

/// What the engine holds of the pane's view after it starts again, its process still running.
fn restart(rig: &mut Rig) {
    *rig.core.rendered_views_mut() = Default::default();
    found_running(&mut rig.core, &rig.pane);
}

/// A tick that sees the screen, and one after it stood long enough to be looked at.
fn quiet(rig: &mut Rig) {
    for _ in 0..2 {
        advance(&mut rig.core).unwrap();
        rig.advance(look::LOOK_AFTER_MS);
    }
    advance(&mut rig.core).unwrap();
}

fn gates(rig: &mut Rig) -> (bool, bool) {
    let page = rig.read(None).unwrap();
    (page["started"] == true, page["idle"] == true)
}

#[test]
fn a_harness_at_its_prompt_takes_the_first_message_after_a_restart() {
    let (mut rig, _, terminal) = started();
    restart(&mut rig);
    assert_eq!(gates(&mut rig), (false, false));
    quiet(&mut rig);
    assert_eq!(gates(&mut rig), (true, true));
    assert_eq!(say(&mut rig, "yes", "m-1").unwrap()["complete"], true);
    assert_eq!(terminal.typed(), "\u{1b}[200~yes\u{1b}[201~\r");
}

#[test]
fn a_dialog_a_draft_or_a_turn_on_the_screen_after_a_restart_is_not_typed_into() {
    for (name, screen) in [
        ("a dialog", DIALOG.to_owned()),
        ("a turn", WORKING.to_owned()),
        ("a message left in the line", with_line("yes")),
        ("nothing", String::new()),
    ] {
        let (mut rig, _, terminal) = started();
        show_screen(&mut rig, &screen);
        restart(&mut rig);
        rig.read(None).unwrap();
        quiet(&mut rig);
        assert_eq!(gates(&mut rig), (false, false), "{name}");
        let refused = say(&mut rig, "next", "m-1");
        assert_eq!(kind_of(refused), ErrorKind::TerminalOnly, "{name}");
        assert_eq!(terminal.typed(), "", "{name}");
        // Once the screen is the prompt at rest, it is read again.
        show_screen(&mut rig, AT_PROMPT);
        quiet(&mut rig);
        assert_eq!(gates(&mut rig), (true, true), "{name}");
    }
}

#[test]
fn a_turn_that_ends_after_a_restart_is_told_by_its_hook() {
    let (mut rig, hook, terminal) = started();
    show_screen(&mut rig, WORKING);
    restart(&mut rig);
    rig.read(None).unwrap();
    quiet(&mut rig);
    let refused = say(&mut rig, "next", "m-1");
    assert_eq!(kind_of(refused), ErrorKind::TerminalOnly);
    show_screen(&mut rig, AT_PROMPT);
    turn_ends(&mut rig, &hook);
    assert_eq!(gates(&mut rig), (true, true));
    say(&mut rig, "next", "m-2").unwrap();
    assert!(terminal.typed().ends_with('\r'));
}

#[test]
fn only_a_harness_found_running_whose_view_is_read_and_whose_screen_stands_is_looked_at() {
    // A pane made since the engine started is told of by its hooks.
    let (mut rig, _, _) = started();
    *rig.core.rendered_views_mut() = Default::default();
    rig.read(None).unwrap();
    quiet(&mut rig);
    assert_eq!(gates(&mut rig), (false, false));

    // Nobody reads the view: nothing is looked at, and no tick is asked for it.
    let (mut rig, _, _) = started();
    restart(&mut rig);
    quiet(&mut rig);
    let mut next = crate::tick_due::Next::default();
    crate::rendered_view::dues(&rig.core, &mut next, rig.core.now_ms());
    assert_eq!(next.soonest(), None);

    // A screen that writes is not one at rest, however often the tick runs.
    rig.read(None).unwrap();
    for _ in 0..5 {
        rig.advance(look::LOOK_AFTER_MS);
        show_screen(&mut rig, AT_PROMPT);
        advance(&mut rig.core).unwrap();
    }
    assert_eq!(gates(&mut rig), (false, false));
    quiet(&mut rig);
    assert_eq!(gates(&mut rig), (true, true));
}
