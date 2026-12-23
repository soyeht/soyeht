//! A harness that tells the questions of a reply at once (Gemini CLI): the question its hook told
//! last may not be the one its screen asks, so it is answered only when both say the same line.

use super::*;

/// A pane that runs Gemini CLI, with a client reading its view, and the connection of its hook.
fn gemini() -> (Rig, String) {
    pane_of(GEMINI)
}

fn ask(rig: &mut Rig, hook: &str, line: &str) {
    tell_ask(rig, hook, asked_line(GEMINI, "run_shell_command", line));
}

/// Tells the hook that the shell tool ran `line`.
fn ran(rig: &mut Rig, hook: &str, line: &str) {
    let call = json!({"harness": GEMINI, "event": "settled",
        "tool": "run_shell_command", "summary": line});
    tell_ask(rig, hook, call);
}

/// Ends the turn: the next question shown is answered again.
fn answered_after_the_turn(rig: &mut Rig, hook: &str) {
    tell_ask(rig, hook, settled(GEMINI));
    let options = offered_once_shown(rig, hook, "touch ./probe-file");
    assert_eq!(options, ["1", "\u{1b}"]);
}

/// What the phone is offered for `line` once it was asked, its dialog is on the screen and every
/// wait is over.
fn offered_once_shown(rig: &mut Rig, hook: &str, line: &str) -> Vec<String> {
    ask(rig, hook, line);
    draw(rig, GEMINI, line);
    wait_out(rig);
    offered(rig)
}

#[test]
fn the_answers_come_after_a_while_and_only_for_the_line_on_the_screen() {
    let (mut rig, hook) = gemini();
    draw(&mut rig, GEMINI, "touch ./probe-file");
    ask(&mut rig, &hook, "touch ./probe-file");
    let id = id_of(&last_item(&mut rig));
    // Another question of the same reply may still be on its way: nothing to tap yet.
    assert!(offered(&mut rig).is_empty());
    assert_eq!(
        kind_of(answer(&mut rig, &id, "1")),
        ErrorKind::InvalidParams
    );
    rig.changes();
    wait_out(&mut rig);
    assert_eq!(offered(&mut rig), ["1", "\u{1b}"]);
    assert_eq!(rig.changes().len(), 1, "the clients are told once");
    // The screen moved on (another dialog of the reply): the key would answer that one.
    draw(&mut rig, GEMINI, "touch ./probe-else");
    assert_eq!(
        kind_of(answer(&mut rig, &id, "1")),
        ErrorKind::StaleReference
    );
}

#[test]
fn a_question_has_answers_only_once_its_dialog_is_on_the_screen() {
    // The hook of the dialog on the screen was lost, and only this later one arrived.
    let (mut rig, hook) = gemini();
    draw(&mut rig, GEMINI, "touch ./probe-else");
    ask(&mut rig, &hook, "touch ./probe-file");
    wait_out(&mut rig);
    assert!(offered(&mut rig).is_empty());
    // It is looked for again when the pane writes, however late.
    draw(&mut rig, GEMINI, "touch ./probe-file");
    wait_out(&mut rig);
    assert_eq!(offered(&mut rig), ["1", "\u{1b}"]);
}

#[test]
fn two_questions_told_together_leave_no_answers_until_the_turn_ends() {
    let (mut rig, hook) = gemini();
    ask(&mut rig, &hook, "touch ./probe-else");
    for line in ["touch ./probe-file", "touch ./probe-more"] {
        let options = offered_once_shown(&mut rig, &hook, line);
        assert!(options.is_empty(), "{line}");
        let id = id_of(&last_item(&mut rig));
        assert_eq!(
            kind_of(answer(&mut rig, &id, "1")),
            ErrorKind::InvalidParams
        );
    }
    answered_after_the_turn(&mut rig, &hook);
}

#[test]
fn a_question_that_could_not_be_read_leaves_none_to_the_ones_after_it() {
    let (mut rig, hook) = gemini();
    let unread = json!({"harness": GEMINI, "event": "asked", "truncated": true});
    tell_ask(&mut rig, &hook, unread);
    // Even once something is typed, which of the dialogs is on the screen is not known.
    let pane = rig.pane.clone();
    input_sent(&mut rig.core, &pane, &STANDARD.encode(b"1"));
    assert!(offered_once_shown(&mut rig, &hook, "touch ./probe-file").is_empty());
}

#[test]
fn a_question_told_after_input_ended_one_has_no_answers_until_that_call_ran() {
    let (mut rig, hook) = gemini();
    let pane = rig.pane.clone();
    ask(&mut rig, &hook, "touch ./probe-else");
    input_sent(&mut rig.core, &pane, &STANDARD.encode(b"1"));
    // The hook of the second call of the reply arrives only now.
    assert!(offered_once_shown(&mut rig, &hook, "touch ./probe-file").is_empty());
    // The tool of the last question told ran: every dialog before it is over.
    ran(&mut rig, &hook, "touch ./probe-file");
    ask(&mut rig, &hook, "touch ./probe-file");
    wait_out(&mut rig);
    assert_eq!(offered(&mut rig), ["1", "\u{1b}"]);
}

#[test]
fn the_end_of_the_last_call_told_is_enough_only_when_both_lines_were_shown_as_drawn() {
    let (hidden, seen) = ("touch\t./probe-else", "touch ./probe-file");
    for (first, second, enough) in [
        (hidden, seen, false),
        (seen, hidden, false),
        ("touch ./probe-else", seen, true),
    ] {
        let (mut rig, hook) = gemini();
        ask(&mut rig, &hook, first);
        ask(&mut rig, &hook, second);
        ran(&mut rig, &hook, second);
        let options = offered_once_shown(&mut rig, &hook, seen);
        assert_eq!(!options.is_empty(), enough, "{first:?} then {second:?}");
        answered_after_the_turn(&mut rig, &hook);
    }
}

#[test]
fn the_end_of_a_call_with_no_line_does_not_end_the_question_held() {
    let (mut rig, hook) = gemini();
    ask(&mut rig, &hook, "touch ./probe-else");
    // A tool that needed no question and has no line to name ran.
    let read = json!({"harness": GEMINI, "event": "settled", "tool": "read_many_files"});
    tell_ask(&mut rig, &hook, read);
    assert!(rig.core.rendered_views().prompts.contains_key(&rig.pane));
    assert!(offered_once_shown(&mut rig, &hook, "touch ./probe-file").is_empty());
}
