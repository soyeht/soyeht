//! What the screen says of a message (contract 28, section 5): the engine types only into the
//! input prompt it sees, and after an interrupt, which no hook tells, the screen says when the
//! harness is back at it.

use super::super::{look, say::dues};
use super::prompt::{ask_about, kind_of, show_screen};
use super::say_stand_in::{
    AT_PROMPT, Terminal, answered, begin, cursor, entered, entering, finish, hook_says, idle,
    input, pasted, pasting_yes, say, say_at, say_params, started, turn_ends, typed_yes, with_line,
    work,
};
use super::*;
use crate::offload::Offload;
use soyeht_pane_state::HarnessIdentity;
use soyeht_protocol::ErrorKind;
use std::sync::atomic::Ordering;

macro_rules! claude_screen {
    ($name:literal) => {
        include_str!(concat!(
            "../../../../soyeht-transcript/tests/fixtures/claude/",
            $name,
            ".txt"
        ))
    };
}

macro_rules! codex_screen {
    ($name:literal) => {
        include_str!(concat!(
            "../../../../soyeht-transcript/tests/fixtures/codex/",
            $name,
            ".txt"
        ))
    };
}

const CODEX: &str = "registry.codex-acp";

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

/// The message "yes" with its paste written and drawn, and the look for it on its way.
fn second_look(rig: &mut Rig) -> Offload {
    let pasted = pasting_yes(rig);
    entering(pasted(rig))
}

fn withheld(refused: &str) -> Value {
    json!({"acceptedBytes": pasted("yes").len(), "complete": false, "refused": refused})
}

#[test]
fn a_dialog_that_appears_after_the_paste_holds_the_enter_back() {
    // A dialog no hook told, or a screen cleared, as the message is pasted.
    for screen in [DIALOG, ""] {
        let (mut rig, _, terminal) = started();
        let pasting = pasting_yes(&mut rig);
        show_screen(&mut rig, screen);
        let outcome = pasting(&mut rig);
        let result = finish(&mut rig, outcome).unwrap();
        assert_eq!(result, withheld("terminal_only"), "{screen}");
        assert_eq!(terminal.typed(), pasted("yes"), "no Enter");
    }
}

#[test]
fn a_dialog_that_appears_while_the_message_is_looked_for_holds_the_enter_back() {
    let (mut rig, _, terminal) = started();
    let look = second_look(&mut rig);
    // The look reads the message in the input line, and the dialog is drawn meanwhile.
    let look = work(&mut rig, look);
    show_screen(&mut rig, DIALOG);
    let outcome = look(&mut rig);
    assert_eq!(
        finish(&mut rig, outcome).unwrap(),
        withheld("terminal_only")
    );
    assert_eq!(terminal.typed(), pasted("yes"), "no Enter");
}

#[test]
fn the_enter_waits_for_the_screen_to_show_the_message() {
    // The harness draws nothing of the paste: the empty prompt is not the message's.
    let (mut rig, _, terminal) = started();
    terminal.echoes.store(false, Ordering::SeqCst);
    let at = cursor(&mut rig);
    assert_eq!(
        say_at(&mut rig, &at, "yes", "m-1").unwrap(),
        withheld("terminal_only")
    );
    // Nor is the screen that showed those words before the paste.
    let (mut rig, _, other) = started();
    other.echoes.store(false, Ordering::SeqCst);
    show_screen(&mut rig, &with_line("yes"));
    let at = cursor(&mut rig);
    assert_eq!(
        say_at(&mut rig, &at, "yes", "m-1").unwrap(),
        withheld("terminal_only")
    );
    assert_eq!(terminal.typed() + &other.typed(), pasted("yes").repeat(2));

    // A screen read while the harness draws the paste is read again.
    let (mut rig, _, terminal) = started();
    terminal.echoes.store(false, Ordering::SeqCst);
    let look = second_look(&mut rig);
    show_screen(&mut rig, "");
    let early = work(&mut rig, look);
    show_screen(&mut rig, &with_line("yes"));
    let outcome = early(&mut rig);
    typed_yes(&mut rig, outcome, &terminal);
}

#[test]
fn a_look_the_pane_wrote_under_is_taken_again_and_not_without_end() {
    let (mut rig, _, terminal) = started();
    let mut offload = second_look(&mut rig);
    let mut looks = 0;
    let result = loop {
        let (_, work, _) = offload.into_parts();
        let apply = work();
        looks += 1;
        // The pane writes after every look was taken, the message still in the line.
        show_screen(&mut rig, &with_line("yes"));
        match apply(&mut rig.core).unwrap() {
            Outcome::Offload(next) => offload = next,
            Outcome::Reply(result) => break result,
            _ => panic!("neither waited nor answered"),
        }
    };
    assert_eq!(result, withheld("pane_busy"));
    // The looks and the waits between them.
    assert_eq!(looks, 11);
    assert_eq!(terminal.typed(), pasted("yes"), "no Enter");

    // Nor for longer than three seconds, however few the looks so far.
    let (mut rig, _, terminal) = started();
    terminal.echoes.store(false, Ordering::SeqCst);
    let offload = second_look(&mut rig);
    rig.advance(3_000);
    let apply = work(&mut rig, offload);
    assert_eq!(answered(apply(&mut rig)), withheld("terminal_only"));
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

#[test]
fn a_screen_that_says_a_turn_runs_is_not_typed_into_whatever_the_hooks_said() {
    let (mut rig, _, terminal) = started();
    show_screen(&mut rig, claude_screen!("prompts/working"));
    assert!(idle(&mut rig));
    assert_eq!(kind_of(say(&mut rig, "yes", "m-1")), ErrorKind::HarnessBusy);
    assert!(!idle(&mut rig), "the clients are told to wait");
    show_screen(&mut rig, AT_PROMPT);
    tick(&mut rig);
    assert!(idle(&mut rig), "and told when it rests");
    assert_eq!(terminal.typed(), "");
    say(&mut rig, "yes", "m-1").unwrap();
}

/// A message whose Enter was withheld for a dialog, which is dismissed, the message left in the
/// input line and the turn over.
fn left_in_the_line() -> (Rig, String, Terminal) {
    let (mut rig, hook, terminal) = started();
    let pasting = pasting_yes(&mut rig);
    show_screen(&mut rig, DIALOG);
    let outcome = pasting(&mut rig);
    assert_eq!(
        finish(&mut rig, outcome).unwrap(),
        withheld("terminal_only")
    );
    show_screen(&mut rig, &with_line("yes"));
    (rig, hook, terminal)
}

#[test]
fn a_message_left_in_the_input_line_is_said_so_until_the_line_is_empty() {
    let (mut rig, hook, terminal) = left_in_the_line();
    // While the turn runs or after it ended, at the hooks' word or after an interrupt.
    assert_eq!(kind_of(say(&mut rig, "next", "m-2")), ErrorKind::InputLeft);
    turn_ends(&mut rig, &hook);
    assert_eq!(kind_of(say(&mut rig, "next", "m-3")), ErrorKind::InputLeft);
    input(&mut rig, b"\x1b", "esc");
    assert_eq!(kind_of(say(&mut rig, "next", "m-4")), ErrorKind::InputLeft);
    assert_eq!(terminal.typed(), pasted("yes") + "\u{1b}");
    // The person clears the line in the terminal: no hook says so, the screen does.
    input(&mut rig, b"\x15", "clear");
    show_screen(&mut rig, AT_PROMPT);
    assert_eq!(
        kind_of(say(&mut rig, "next", "m-5")),
        ErrorKind::HarnessBusy
    );
    tick(&mut rig);
    assert!(idle(&mut rig));
    say(&mut rig, "next", "m-6").unwrap();
    assert_eq!(
        terminal.typed(),
        pasted("yes") + "\u{1b}\u{15}" + &entered("next")
    );
    // Sent whole, nothing is left: a draft typed since is the person's own.
    turn_ends(&mut rig, &hook);
    show_screen(&mut rig, &with_line("a draft"));
    say(&mut rig, "more", "m-7").unwrap();
}

#[test]
fn a_line_that_shows_only_a_suggestion_is_an_empty_line() {
    let (mut rig, hook, terminal) = left_in_the_line();
    // The person sent what was left at the computer, and the program suggests what to say next.
    input(&mut rig, b"\r", "send");
    turn_ends(&mut rig, &hook);
    show_screen(
        &mut rig,
        include_str!(
            "../../../../soyeht-transcript/tests/fixtures/claude/prompts/empty-suggestion.ansi"
        ),
    );
    say(&mut rig, "next", "m-2").unwrap();
    assert_eq!(terminal.typed(), pasted("yes") + "\r" + &entered("next"));
}

#[test]
fn a_prompt_the_person_sent_frees_the_line_whatever_the_screen_draws() {
    let (mut rig, hook, terminal) = left_in_the_line();
    // The screen keeps showing text in the line. A hook of an older turn that arrives late says
    // nothing of the line: nobody typed since the message was left.
    hook_says(&mut rig, &hook, json!({"promptSent": true}));
    turn_ends(&mut rig, &hook);
    assert_eq!(kind_of(say(&mut rig, "next", "m-2")), ErrorKind::InputLeft);
    // A key alone leaves the message there, and so do the other hooks of a turn.
    input(&mut rig, b"\x1b[D", "left");
    hook_says(&mut rig, &hook, json!({"tool": "Bash"}));
    turn_ends(&mut rig, &hook);
    assert_eq!(kind_of(say(&mut rig, "next", "m-3")), ErrorKind::InputLeft);
    // The person presses Enter and the program says it took a prompt.
    input(&mut rig, b"\r", "send");
    hook_says(&mut rig, &hook, json!({"promptSent": true}));
    turn_ends(&mut rig, &hook);
    say(&mut rig, "next", "m-4").unwrap();
    assert_eq!(
        terminal.typed(),
        pasted("yes") + "\u{1b}[D\r" + &entered("next")
    );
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

/// A pane Soyeht started with the second harness whose dialogs are reported, its record read and a
/// turn over, which is how it is known to be past its start.
fn started_codex() -> (Rig, Terminal) {
    let mut rig = Rig::new(true);
    let session = rig.core.terminal_harnesses.get_mut(&rig.pane).unwrap();
    session.harness = HarnessIdentity::known(CODEX, None).unwrap();
    let folder = rig.home.join(".codex/sessions/2026/12/01");
    std::fs::create_dir_all(&folder).unwrap();
    let record = json!({"timestamp":"2026-12-01T10:00:00.000Z","type":"response_item",
        "payload":{"type":"message","role":"user",
            "content":[{"type":"input_text","text":"a"}]}});
    let file = format!("rollout-2026-12-01T10-00-00-{SESSION}.jsonl");
    std::fs::write(folder.join(file), format!("{record}\n")).unwrap();
    rig.advance(interval());
    rig.read(None).unwrap();
    let terminal = Terminal::link(&mut rig);
    terminal.echoes.store(false, Ordering::SeqCst);
    let hook = rig.pane_connection();
    rig.bind(&hook, CODEX, SESSION).unwrap();
    rig.read(None).unwrap();
    let told = json!({"harness": CODEX, "event": "settled", "turnEnded": true});
    rig.call_as(&hook, "pane.view.ask", told).unwrap();
    rig.read(None).unwrap();
    (rig, terminal)
}

#[test]
fn the_second_harness_is_typed_for_only_into_its_own_prompt() {
    let prompt = codex_screen!("prompts/start");
    for (name, screen) in [
        ("its dialog", codex_screen!("screens/command")),
        ("its model menu", codex_screen!("prompts/model-menu")),
        ("another program's prompt", AT_PROMPT),
    ] {
        let (mut rig, terminal) = started_codex();
        show_screen(&mut rig, screen);
        let refused = say(&mut rig, "yes", "m-1");
        assert_eq!(kind_of(refused), ErrorKind::TerminalOnly, "{name}");
        assert_eq!(terminal.typed(), "", "{name}");
    }

    let (mut rig, terminal) = started_codex();
    show_screen(&mut rig, prompt);
    let pasting = pasting_yes(&mut rig);
    let empty = "› Ask Codex to do anything";
    assert_eq!(prompt.matches(empty).count(), 1);
    show_screen(&mut rig, &prompt.replace(empty, "› yes"));
    let outcome = pasting(&mut rig);
    typed_yes(&mut rig, outcome, &terminal);
}

#[test]
fn a_pane_too_large_to_look_at_is_typed_for_in_the_terminal() {
    let (mut rig, _, terminal) = started();
    let at = cursor(&mut rig);
    let stored = &mut rig.core.panes.get_mut(&rig.pane).unwrap().stored;
    (stored.pane.rows, stored.pane.cols) = (400, 300);
    let refused = say_at(&mut rig, &at, "yes", "m-1");
    assert_eq!(kind_of(refused), ErrorKind::TerminalOnly);
    assert_eq!(terminal.typed(), "");
}

#[test]
fn a_clock_step_back_does_not_stall_post_interrupt_prompt_looks() {
    let (mut rig, _) = at_work();
    input(&mut rig, b"\x1b", "esc");
    show_screen(&mut rig, AT_PROMPT);
    rig.advance(-3_600_000);
    assert_eq!(next_look(&rig), Some(Duration::ZERO));
    advance(&mut rig.core).unwrap();
    assert!(idle(&mut rig));
}
