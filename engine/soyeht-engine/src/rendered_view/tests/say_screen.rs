//! What the screen says of a message (contract 28, section 5): the engine types only into the
//! input prompt it sees, and after an interrupt, which no hook tells, the screen says when the
//! harness is back at it.

use super::super::{look, say::dues};
use super::prompt::{ask_about, kind_of, show_screen};
use super::say::{
    AT_PROMPT, Terminal, answered, begin, begin_paste, cursor, entered, entering, hook_says, idle,
    input, pasted, say, say_params, started, turn_ends, work,
};
use super::*;
use soyeht_protocol::ErrorKind;

macro_rules! claude_screen {
    ($name:literal) => {
        include_str!(concat!(
            "../../../../soyeht-transcript/tests/fixtures/claude/",
            $name,
            ".txt"
        ))
    };
}

/// Claude Code's dialog for a command, its `Enter` allowing it.
const DIALOG: &str = claude_screen!("screens/command");

/// A tick once the next look for the prompt is due.
fn tick(rig: &mut Rig) {
    rig.advance(look::LOOK_AFTER_MS);
    advance(&mut rig.core).unwrap();
}

/// How long until the tick must run for a look after an interrupt.
fn next_look(rig: &Rig) -> Option<Duration> {
    let mut next = crate::tick_due::Next::default();
    dues(&rig.core, &mut next, rig.core.now_ms());
    next.soonest()
}

#[test]
fn a_message_is_typed_only_into_the_input_prompt_the_screen_shows() {
    let (mut rig, _, terminal) = started();
    for (name, screen) in [
        ("a command dialog", DIALOG),
        ("the model menu", claude_screen!("prompts/model-menu")),
        ("the trust dialog", claude_screen!("prompts/trust")),
        ("a startup notice", claude_screen!("prompts/startup-notice")),
        ("nothing", ""),
    ] {
        // What the engine was told still says the harness waits at its prompt.
        show_screen(&mut rig, screen);
        assert!(idle(&mut rig), "{name}");
        let refused = say(&mut rig, "1", name);
        assert_eq!(kind_of(refused), ErrorKind::TerminalOnly, "{name}");
        assert!(idle(&mut rig), "{name}");
    }
    assert_eq!(terminal.typed(), "");
    // The same key, refused before, types once the prompt is there.
    show_screen(&mut rig, AT_PROMPT);
    say(&mut rig, "1. first", "nothing").unwrap();
    assert_eq!(terminal.typed(), entered("1. first"));
}

#[test]
fn a_dialog_that_outlived_its_turn_or_a_restart_of_the_engine_gets_nothing() {
    // An engine that just started knows nothing of the pane, and the first hook it hears is the
    // end of a turn, with a dialog on the screen.
    let mut rig = Rig::read_once();
    let terminal = Terminal::link(&mut rig);
    let hook = rig.pane_connection();
    show_screen(&mut rig, DIALOG);
    assert_eq!(kind_of(say(&mut rig, "1", "m-1")), ErrorKind::TerminalOnly);
    turn_ends(&mut rig, &hook);
    assert!(idle(&mut rig));
    assert_eq!(kind_of(say(&mut rig, "1", "m-2")), ErrorKind::TerminalOnly);
    assert_eq!(terminal.typed(), "");
}

#[test]
fn the_end_of_a_turn_ends_every_question_asked_in_it() {
    // Two subagents ask, the person answers at the computer, the turn ends.
    let (mut rig, hook, terminal) = started();
    ask_about(&mut rig, &hook, "Bash");
    ask_about(&mut rig, &hook, "Write");
    input(&mut rig, b"1", "k-1");
    input(&mut rig, b"1", "k-2");
    show_screen(&mut rig, AT_PROMPT);
    turn_ends(&mut rig, &hook);
    assert!(idle(&mut rig));
    say(&mut rig, "go on", "m-1").unwrap();
    assert_eq!(terminal.typed(), "11".to_owned() + &entered("go on"));
}

#[test]
fn a_prompt_that_is_gone_after_the_paste_holds_the_enter_back() {
    // A dialog that no hook told appears as the message is pasted, or the screen is cleared.
    for screen in [DIALOG, ""] {
        let (mut rig, _, terminal) = started();
        let at = cursor(&mut rig);
        let params = say_params(&rig, &at, "yes", "m-1");
        let pasting = work(begin_paste(&mut rig, params));
        show_screen(&mut rig, screen);
        let look = work(entering(pasting(&mut rig)));
        let result = answered(look(&mut rig));
        assert_eq!(
            result,
            json!({"acceptedBytes": pasted("yes").len(), "complete": false,
                "refused": "terminal_only"})
        );
        assert_eq!(terminal.typed(), pasted("yes"), "no Enter");
    }

    // A screen read while the harness draws the paste is read again.
    let (mut rig, _, terminal) = started();
    let at = cursor(&mut rig);
    let params = say_params(&rig, &at, "yes", "m-1");
    let pasting = work(begin_paste(&mut rig, params));
    show_screen(&mut rig, "");
    let early = work(entering(pasting(&mut rig)));
    show_screen(&mut rig, AT_PROMPT);
    let again = work(entering(early(&mut rig)));
    let enter = work(entering(again(&mut rig)));
    assert_eq!(answered(enter(&mut rig))["complete"], true);
    assert_eq!(terminal.typed(), entered("yes"));
}

#[test]
fn a_screen_that_changes_at_each_look_or_is_read_too_slowly_is_busy() {
    let (mut rig, _, terminal) = started();
    let at = cursor(&mut rig);
    let params = say_params(&rig, &at, "hi", "m-1");
    let mut offload = begin(&mut rig, "pane.view.say", params);
    let refused = loop {
        let (_, work, _) = offload.into_parts();
        let apply = work();
        show_screen(&mut rig, AT_PROMPT);
        match apply(&mut rig.core) {
            Ok(Outcome::Offload(next)) => offload = next,
            Ok(_) => panic!("a screen that changed was taken for the one read"),
            Err(error) => break error,
        }
    };
    assert_eq!(kind_of(Err(refused)), ErrorKind::PaneBusy);

    *rig.looks.limit.lock().unwrap() = Some(Duration::ZERO);
    assert_eq!(kind_of(say(&mut rig, "hi", "m-1")), ErrorKind::PaneBusy);
    assert_eq!(terminal.typed(), "");
    *rig.looks.limit.lock().unwrap() = None;
    say(&mut rig, "hi", "m-1").unwrap();
    assert_eq!(terminal.typed(), entered("hi"));
}

/// A pane whose harness works on a message that was said.
fn at_work() -> (Rig, String) {
    let (mut rig, hook, _) = started();
    say(&mut rig, "one", "m-1").unwrap();
    show_screen(&mut rig, claude_screen!("prompts/working"));
    assert!(!idle(&mut rig));
    (rig, hook)
}

#[test]
fn after_an_interrupt_the_screen_says_when_the_harness_is_at_its_prompt() {
    // Esc, as a client types it and as a terminal with its keyboard protocol on types it.
    for interrupt in [&b"\x1b"[..], b"\x1b[27u"] {
        let (mut rig, _) = at_work();
        assert_eq!(next_look(&rig), None);
        input(&mut rig, interrupt, "esc");
        assert_eq!(next_look(&rig), Some(Duration::from_millis(750)));
        // The turn still runs as the first look reads it.
        tick(&mut rig);
        assert!(!idle(&mut rig));
        show_screen(&mut rig, AT_PROMPT);
        rig.changes();
        tick(&mut rig);
        assert_eq!(rig.changes().len(), 1, "the clients are told");
        assert!(idle(&mut rig));
        assert_eq!(next_look(&rig), None);
        say(&mut rig, "two", "m-2").unwrap();
    }
}

#[test]
fn a_message_the_harness_put_back_or_another_key_leaves_it_busy() {
    // The harness put the message back in its line: it is not empty. The looks end.
    let (mut rig, _) = at_work();
    input(&mut rig, b"\x1b", "esc");
    show_screen(&mut rig, claude_screen!("prompts/interrupted-restored"));
    for _ in 0..8 {
        assert!(next_look(&rig).is_some());
        tick(&mut rig);
    }
    assert_eq!(next_look(&rig), None);
    show_screen(&mut rig, AT_PROMPT);
    tick(&mut rig);
    assert!(!idle(&mut rig));

    // A key that interrupts nothing, or a hook after the Esc: no look says anything.
    for after_esc in [false, true] {
        let (mut rig, hook) = at_work();
        if after_esc {
            input(&mut rig, b"\x1b", "esc");
            hook_says(&mut rig, &hook, json!({"event": "working"}));
        } else {
            input(&mut rig, b"x", "x");
        }
        show_screen(&mut rig, AT_PROMPT);
        assert_eq!(next_look(&rig), None, "{after_esc}");
        tick(&mut rig);
        assert!(!idle(&mut rig), "{after_esc}");
    }
}
