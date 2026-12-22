//! A harness that tells the questions of a reply at once (Gemini CLI): the question its hook told
//! last may not be the one its screen asks, so it is answered only when both say the same line.

use super::*;

const GEMINI: &str = "registry.gemini";

/// The real dialog for `touch ./probe-file` (`soyeht-transcript`'s screen fixtures).
const DIALOG: &str =
    include_str!("../../../../../soyeht-transcript/tests/fixtures/gemini/screens/one.txt");

/// A pane that runs Gemini CLI, with a client reading its view, and the connection of its hook.
fn gemini() -> (Rig, String) {
    let mut rig = Rig::new(false);
    let hook = rig.pane_connection();
    rig.bind(&hook, GEMINI, SESSION).unwrap();
    rig.read(None).unwrap();
    (rig, hook)
}

/// The pane's screen now shows the dialog of `line` (as long as the fixture's, so its box fits).
fn draw(rig: &mut Rig, line: &str) {
    let screen = DIALOG
        .replace("touch ./probe-file", line)
        .replace('\n', "\r\n");
    let bytes = format!("\u{1b}[2J\u{1b}[H{screen}").into_bytes();
    let held = &mut rig.core.panes.get_mut(&rig.pane).unwrap().screen;
    held.append_data(held.next_offset(), bytes).unwrap();
}

fn tell_ask(rig: &mut Rig, hook: &str, told: Value) {
    rig.call_as(hook, "pane.view.ask", told).unwrap();
}

fn ask(rig: &mut Rig, hook: &str, line: &str) {
    tell_ask(rig, hook, asked_line(GEMINI, "run_shell_command", line));
}

/// Longer than every wait the engine gives a question, a tick at a time.
fn wait_out(rig: &mut Rig) {
    for _ in 0..5 {
        rig.advance(1_000);
        advance(&mut rig.core).unwrap();
    }
}

fn offered(rig: &mut Rig) -> Vec<String> {
    option_ids(&last_item(rig))
}

/// What the phone is offered for `line` once it was asked, its dialog is on the screen and every
/// wait is over.
fn offered_once_shown(rig: &mut Rig, hook: &str, line: &str) -> Vec<String> {
    ask(rig, hook, line);
    draw(rig, line);
    wait_out(rig);
    offered(rig)
}

#[test]
fn the_answers_come_after_a_while_and_only_for_the_line_on_the_screen() {
    let (mut rig, hook) = gemini();
    draw(&mut rig, "touch ./probe-file");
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
    draw(&mut rig, "touch ./probe-else");
    assert_eq!(
        kind_of(answer(&mut rig, &id, "1")),
        ErrorKind::StaleReference
    );
}

#[test]
fn a_question_whose_dialog_the_screen_never_shows_has_no_answers() {
    // The hook of the dialog on the screen was lost, and only this later one arrived.
    let (mut rig, hook) = gemini();
    draw(&mut rig, "touch ./probe-else");
    ask(&mut rig, &hook, "touch ./probe-file");
    wait_out(&mut rig);
    assert!(offered(&mut rig).is_empty());
    // It is not looked for forever.
    draw(&mut rig, "touch ./probe-file");
    wait_out(&mut rig);
    assert!(offered(&mut rig).is_empty());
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
    tell_ask(&mut rig, &hook, settled(GEMINI));
    let options = offered_once_shown(&mut rig, &hook, "touch ./probe-file");
    assert_eq!(options, ["1", "\u{1b}"]);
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
    let ran = json!({"harness": GEMINI, "event": "settled",
        "tool": "run_shell_command", "summary": "touch ./probe-file"});
    tell_ask(&mut rig, &hook, ran);
    ask(&mut rig, &hook, "touch ./probe-file");
    wait_out(&mut rig);
    assert_eq!(offered(&mut rig), ["1", "\u{1b}"]);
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
