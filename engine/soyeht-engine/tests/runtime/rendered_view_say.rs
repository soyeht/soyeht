//! `pane.view.say` through the running engine, a real terminal and the real `soyeht` command
//! (contract 28, section 5): the engine types a person's message into a harness Soyeht started only
//! while its hooks say it waits at its prompt, and withholds the Enter when they say otherwise
//! before it goes.

use super::rendered_view::{SESSION, line, record_in_home};
use super::rendered_view_questions::{bound_pane, hook, permission_request};
use super::terminal_sender::create_terminal_with;
use super::*;

/// A terminal pane Soyeht started with Claude Code, whose program is a stand-in that takes the
/// terminal's bytes as they come and keeps them where the test reads them.
struct Harness {
    rig: Rig,
    client: Client,
    pane: String,
    binding: String,
    typed: PathBuf,
}

impl Harness {
    fn start() -> Self {
        let rig = Rig::with_own_search_path();
        let mut client = rig.client();
        let typed = rig.path.join("typed");
        let kept = rig.path.join("launch-binding");
        let done = rig.path.join("launch-done");
        write_script(
            &rig.path.join("bin").join("claude"),
            &format!(
                "#!/bin/sh\ncase \"$1\" in --version) echo stand-in; exit 0;; esac\n\
                 stty raw -echo\nprintf '%s' \"$SOYEHT_PANE_BINDING\" > '{}'\n: > '{}'\n: > '{}'\n\
                 exec cat >> '{2}'\n",
                kept.display(),
                done.display(),
                typed.display()
            ),
        );
        let workspace = create_workspace(&mut client, "Say", &rig.path, "say-workspace");
        let pane = create_terminal_with(
            &mut client,
            &workspace,
            "say-pane",
            Some("registry.claude-acp"),
        );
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

    fn prompt_sent(&self) {
        self.says(json!({"hook_event_name": "UserPromptSubmit", "session_id": SESSION}));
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

    /// What the person types at the computer.
    fn key(&mut self, typed: &str) {
        let input = json!({"paneId": self.pane, "bytes": STANDARD.encode(typed),
            "idempotencyKey": uuid::Uuid::new_v4()});
        self.client.call("pane.input", input);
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
    harness.prompt_sent();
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
    harness.prompt_sent();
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
    let page = harness.page();
    let sent = harness.say(&page, "go on", "m-5");
    assert_eq!(sent["result"]["complete"], true, "{sent}");
    harness.wait_for_typed(&entered("go on"));
}

#[test]
fn a_draft_typed_at_the_computer_is_never_sent_with_a_message() {
    let mut harness = Harness::start();
    harness.session_starts();
    harness.prompt_sent();
    harness.key("half a thought");
    harness.turn_ends();
    let page = harness.page();
    assert_eq!(page["idle"], false, "{page}");
    assert_eq!(kind(&harness.say(&page, "yes", "m-1")), "harness_busy");
    harness.wait_for_typed("half a thought");
    // The person sends it and types on before the harness says so: that is a draft too.
    harness.key("\r");
    harness.key("and");
    harness.prompt_sent();
    harness.turn_ends();
    let page = harness.page();
    assert_eq!(kind(&harness.say(&page, "yes", "m-2")), "harness_busy");
    harness.key("\r");
    harness.prompt_sent();
    harness.turn_ends();
    let page = harness.page();
    let sent = harness.say(&page, "yes", "m-3");
    assert_eq!(sent["result"]["complete"], true, "{sent}");
    harness.wait_for_typed(&("half a thought\rand\r".to_owned() + &entered("yes")));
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
