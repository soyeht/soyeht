//! `pane.view.say` through the running engine, a real terminal and the real `soyeht` command
//! (contract 28, section 5): the engine types a person's message into a harness Soyeht started only
//! while its hooks say it waits at its prompt, and withholds the Enter when they say otherwise
//! before it goes.

use super::rendered_view::{SESSION, line, record_in_home};
use super::rendered_view_questions::{bound_pane, hook, permission_request};
use super::*;

/// Claude Code's screen with its empty prompt, as captured from the program: 120 columns by 40
/// rows, the input line on row 38.
const AT_PROMPT: &str =
    include_str!("../../../soyeht-transcript/tests/fixtures/claude/prompts/start.txt");

/// A terminal pane Soyeht started with Claude Code, whose program is a stand-in that draws that
/// screen, takes the terminal's bytes as they come and keeps them where the test reads them. As the
/// program does, it shows a paste in its input line and empties the line at an Enter.
struct Harness {
    rig: Rig,
    client: Client,
    pane: String,
    binding: String,
    typed: PathBuf,
    /// Where the stand-in wrote its process id.
    pid: PathBuf,
}

impl Harness {
    fn start() -> Self {
        let rig = Rig::with_own_search_path();
        let mut client = rig.client();
        let typed = rig.path.join("typed");
        let kept = rig.path.join("launch-binding");
        let done = rig.path.join("launch-done");
        let pid = rig.path.join("launch-pid");
        let screen = rig.path.join("screen");
        let drawn = AT_PROMPT.trim_end_matches('\n').replace('\n', "\r\n");
        fs::write(&screen, drawn).unwrap();
        write_script(
            &rig.path.join("bin").join("claude"),
            &format!(
                r#"#!/bin/sh
case "$1" in --version) echo stand-in; exit 0;; esac
stty raw -echo
printf '\033[2J\033[H'
cat '{screen}'
printf '%s' "$SOYEHT_PANE_BINDING" > '{kept}'
printf '%s' "$$" > '{pid}'
: > '{typed}'
: > '{done}'
while :; do
    dd bs=65536 count=1 2>/dev/null > '{typed}.chunk'
    [ -s '{typed}.chunk' ] || break
    cat '{typed}.chunk' >> '{typed}'
    if [ "$(tail -c 6 '{typed}')" = "$(printf '\033[201~')" ]; then
        printf '\0337\033[38;3H[Pasted text]\0338'
    elif [ "$(tail -c 1 '{typed}')" = "$(printf '\r')" ]; then
        printf '\0337\033[38;1H\033[2K❯ \0338'
    fi
done
"#,
                screen = screen.display(),
                kept = kept.display(),
                typed = typed.display(),
                done = done.display(),
                pid = pid.display(),
            ),
        );
        let workspace = create_workspace(&mut client, "Say", &rig.path, "say-workspace");
        let pane = client.call(
            "pane.create",
            json!({"workspaceId": workspace, "mode": "terminal", "idempotencyKey": "say-pane",
                "harness": "registry.claude-acp", "cols": 120, "rows": 40}),
        );
        let pane = pane["paneId"].as_str().unwrap().to_owned();
        wait_until("the harness program did not start", || {
            done.exists() && typed.exists()
        });
        let binding = fs::read_to_string(kept).unwrap();
        Self {
            rig,
            client,
            pane,
            binding,
            typed,
            pid,
        }
    }

    /// The harness's session-start hook, once its record is there.
    fn session_starts(&mut self) {
        let (_, record) = record_in_home(&self.rig);
        fs::write(&record, line("u1", "user", "hello")).unwrap();
        self.says(
            json!({"hook_event_name": "SessionStart", "session_id": SESSION,
            "source": "startup",
            "transcript_path": soyeht_platform::fs::canonicalize(&record).unwrap()}),
        );
        wait_until("the record was not read", || self.page()["state"] == "live");
    }

    /// The harness's hook with `payload`, run as the harness runs it.
    fn says(&self, payload: Value) {
        hook(&self.rig, &self.binding, &payload);
    }

    fn turn_ends(&self) {
        self.says(json!({"hook_event_name": "Stop", "session_id": SESSION}));
    }

    fn asks(&self) {
        self.says(permission_request(
            "Bash",
            json!({"command": "touch ./probe-file"}),
        ));
    }

    fn page(&mut self) -> Value {
        self.client
            .call("pane.view.read", json!({"paneId": self.pane}))
    }

    fn params(&self, at: &Value, text: &str, key: &str) -> Value {
        json!({"paneId": self.pane, "epoch": at["epoch"], "afterSeq": at["lastSeq"],
            "text": text, "idempotencyKey": key})
    }

    fn say(&mut self, at: &Value, text: &str, key: &str) -> Value {
        let params = self.params(at, text, key);
        self.client.request("pane.view.say", params)
    }

    fn typed(&self) -> String {
        String::from_utf8(fs::read(&self.typed).unwrap()).unwrap()
    }

    fn wait_for_typed(&self, expected: &str) {
        wait_until("the message was not typed", || {
            self.typed().len() >= expected.len()
        });
        assert_eq!(self.typed(), expected);
    }
}

fn kind(response: &Value) -> &str {
    response["error"]["data"]["kind"]
        .as_str()
        .unwrap_or_else(|| panic!("not refused: {response}"))
}

fn pasted(message: &str) -> String {
    format!("\u{1b}[200~{message}\u{1b}[201~")
}

fn entered(message: &str) -> String {
    pasted(message) + "\r"
}

#[test]
fn the_engine_types_the_message_of_a_harness_at_its_prompt_whole_and_once() {
    let mut harness = Harness::start();
    // Nothing is typed before the harness says its session started: it may ask for trust.
    let page = harness.page();
    assert_eq!(
        (&page["reportsQuestions"], &page["started"], &page["idle"]),
        (&json!(true), &json!(false), &json!(false)),
        "{page}"
    );
    assert_eq!(kind(&harness.say(&page, "1", "early")), "terminal_only");

    harness.session_starts();
    let page = harness.page();
    assert_eq!(
        (&page["started"], &page["idle"]),
        (&json!(true), &json!(true))
    );
    let text = "run\u{1b}[201~\rrm x\r\n\u{9b}201~\u{3}done";
    let sent = harness.say(&page, text, "m-1");
    let first = entered("run[201~\nrm x\n201~done");
    assert_eq!(
        sent["result"],
        json!({"acceptedBytes": first.len(), "complete": true}),
        "{sent}"
    );
    harness.wait_for_typed(&first);
    // A retry of the key is answered with the same outcome and types nothing more.
    let page = harness.page();
    assert_eq!(harness.say(&page, text, "m-1")["result"], sent["result"]);
    // The harness works until its turn ends.
    harness.says(json!({"hook_event_name": "UserPromptSubmit", "session_id": SESSION}));
    let page = harness.page();
    assert_eq!(page["idle"], false, "{page}");
    assert_eq!(kind(&harness.say(&page, "next", "m-2")), "harness_busy");

    // A message near the cap arrives whole, in however many writes the terminal takes it.
    harness.turn_ends();
    let page = harness.page();
    let long = "y".repeat(16_000);
    let sent = harness.say(&page, &long, "m-3");
    assert_eq!(sent["result"]["complete"], true, "{sent}");
    harness.wait_for_typed(&(first.clone() + &entered(&long)));
    harness.turn_ends();
    let over = "y".repeat(16_380);
    assert_eq!(kind(&harness.say(&page, &over, "m-4")), "invalid_params");
    assert_eq!(harness.typed(), first + &entered(&long));
}

#[test]
fn a_question_that_appears_after_the_read_is_never_answered_by_a_message() {
    let mut harness = Harness::start();
    harness.session_starts();
    let read = harness.page();
    harness.asks();
    assert_eq!(kind(&harness.say(&read, "yes", "m-1")), "stale_reference");
    let shown = harness.page();
    assert_eq!(kind(&harness.say(&shown, "yes", "m-2")), "stale_reference");
    // The turn ends: the question is over, and a client that never saw it still reads first.
    harness.turn_ends();
    assert_eq!(kind(&harness.say(&read, "yes", "m-3")), "stale_reference");
    let mut other = harness.page();
    other["epoch"] = json!("another");
    assert_eq!(kind(&harness.say(&other, "yes", "m-4")), "stale_reference");
    assert_eq!(harness.typed(), "");
    // A client that read after it says its message, the empty prompt being on the screen.
    let page = harness.page();
    let sent = harness.say(&page, "go on", "m-5");
    assert_eq!(sent["result"]["complete"], true, "{sent}");
    harness.wait_for_typed(&entered("go on"));
}

#[test]
fn a_question_asked_while_the_message_is_on_its_way_gets_no_enter() {
    for hold in ["test-say-hold-before-paste", "test-say-hold-after-paste"] {
        let mut harness = Harness::start();
        harness.session_starts();
        let page = harness.page();
        let held = harness.rig.path.join(hold);
        fs::write(&held, "").unwrap();
        let params = harness.params(&page, "yes", "m-1");
        let request = harness.client.send("pane.view.say", params);
        wait_until("the message did not reach the hold", || {
            harness.rig.path.join(format!("{hold}-reached")).exists()
        });
        // The hook of the dialog reaches the engine while the message is held off the lock.
        harness.asks();
        fs::remove_file(&held).unwrap();
        let answer = harness.client.wait(request);
        assert_eq!(
            answer["result"],
            json!({"acceptedBytes": pasted("yes").len(), "complete": false,
                "refused": "stale_reference"}),
            "{hold}: {answer}"
        );
        harness.wait_for_typed(&pasted("yes"));
    }
}

#[test]
fn a_tool_or_a_subagent_that_starts_says_the_harness_is_at_work() {
    let mut harness = Harness::start();
    harness.session_starts();
    for (event, key) in [("PreToolUse", "m-1"), ("SubagentStart", "m-2")] {
        harness.turn_ends();
        assert_eq!(harness.page()["idle"], true, "{event}");
        harness.says(json!({"hook_event_name": event, "session_id": SESSION}));
        let page = harness.page();
        assert_eq!(page["idle"], false, "{event}");
        assert_eq!(kind(&harness.say(&page, "yes", key)), "harness_busy");
    }
    assert_eq!(harness.typed(), "");
    // A turn that an API error ends runs another hook than `Stop`.
    harness.says(json!({"hook_event_name": "StopFailure", "session_id": SESSION}));
    assert_eq!(harness.page()["idle"], true);
}

#[test]
fn a_harness_soyeht_did_not_start_is_typed_for_in_the_terminal() {
    let rig = Rig::new();
    let mut client = rig.client();
    // A shell pane whose harness tells its session through a hook the person wired.
    let (pane, _) = bound_pane(&rig, &mut client);
    wait_until("the record was not read", || {
        client.call("pane.view.read", json!({"paneId": pane}))["state"] == "live"
    });
    let page = client.call("pane.view.read", json!({"paneId": pane}));
    assert_eq!(page["reportsQuestions"], false, "{page}");
    let refused = client.request(
        "pane.view.say",
        json!({"paneId": pane, "epoch": page["epoch"], "afterSeq": page["lastSeq"],
            "text": "yes", "idempotencyKey": "m-1"}),
    );
    assert_eq!(kind(&refused), "terminal_only");
}

#[test]
fn an_engine_that_starts_again_reads_at_the_screen_that_the_harness_waits() {
    let mut harness = Harness::start();
    harness.session_starts();
    harness.rig.kill_engine();
    // The record the engine finds by itself is the one of the id it gave the harness.
    harness.rig.set_record_session(&harness.pane, SESSION);
    harness.rig.start();
    harness.client = harness.rig.client();
    wait_until("the screen did not say the harness waits", || {
        harness.page()["idle"] == true
    });
    let page = harness.page();
    assert_eq!(page["started"], true, "{page}");
    let sent = harness.say(&page, "go on", "m-1");
    assert_eq!(sent["result"]["complete"], true, "{sent}");
    harness.wait_for_typed(&entered("go on"));
}

/// Nothing is typed for a harness that exited while the engine was down: the supervisor says so,
/// whatever the screen it left shows.
#[test]
fn a_harness_that_exited_while_the_engine_was_down_takes_no_message() {
    let mut harness = Harness::start();
    harness.session_starts();
    harness.rig.kill_engine();
    let pid = fs::read_to_string(&harness.pid).unwrap();
    let killed = std::process::Command::new("kill")
        .args(["-KILL", &pid])
        .status()
        .unwrap();
    assert!(killed.success());
    harness.rig.start();
    harness.client = harness.rig.client();
    harness.client.wait_state(&harness.pane, "dead");
    // Longer than a screen has to stand still before the engine reads it as the harness's.
    std::thread::sleep(std::time::Duration::from_secs(2));
    let page = harness.page();
    assert_eq!(
        (&page["started"], &page["idle"]),
        (&json!(false), &json!(false)),
        "{page}"
    );
    assert_eq!(kind(&harness.say(&page, "next", "m-1")), "stale_reference");
    assert_eq!(harness.typed(), "");
}
