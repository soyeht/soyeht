//! The person's message is in the transcript from the moment its turn starts, once, whatever the
//! adapter repeats of it and whenever it does (contract 04, R17).

use super::*;

/// A turn of the stand-in that thinks, waits for its release and then answers.
const HELD_TURN: &str = "quiet-then-resume";

struct Held {
    rig: Rig,
    client: Client,
    pane: String,
    session: String,
}

impl Held {
    /// An agent pane whose adapter repeats the person's message in the turn as `echo` says.
    fn new(echo: &str) -> Self {
        let rig = Rig::new();
        let (mut client, pane) = rig.agent();
        let session = client.pane(&pane)["agent"]["sessionId"]
            .as_str()
            .unwrap()
            .to_owned();
        fs::write(rig.path.join("native/user-echo"), echo).unwrap();
        let client = rig.subscribed_client();
        Self {
            rig,
            client,
            pane,
            session,
        }
    }

    fn prompt(&mut self, text: &str, attachments: &Value) -> Value {
        let mut params = json!({"paneId":self.pane,"text":text,"idempotencyKey":text});
        if attachments != &json!([]) {
            params["attachments"] = attachments.clone();
        }
        self.client.call("pane.prompt", params)["promptId"].clone()
    }

    fn release(&self) {
        let release = format!("native/quiet-then-resume-{}.release", self.session);
        fs::write(self.rig.path.join(release), b"").unwrap();
    }

    /// Waits for the update of the pane that says the turn of `prompt` is running, which is what a
    /// client goes by.
    fn started(&mut self, prompt: &Value) {
        self.client.wait_for_notification("pane.updated", |update| {
            update["pane"]["agent"]["activePromptId"] == *prompt
        });
    }

    fn waiting(&mut self) -> Vec<Value> {
        self.client
            .call("pane.queue.list", json!({"paneId":self.pane}))["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|item| item["promptId"].clone())
            .collect()
    }
}

fn said(items: &[Value]) -> Vec<Value> {
    items
        .iter()
        .filter(|item| item["role"] == "user")
        .cloned()
        .collect()
}

/// The place of the first item of `items` that `matches`.
fn place(items: &[Value], matches: impl Fn(&Value) -> bool) -> usize {
    let mut ordered: Vec<_> = items.iter().collect();
    ordered.sort_by_key(|item| item["seq"].as_str().unwrap().parse::<u64>().unwrap());
    ordered.into_iter().position(matches).unwrap()
}

fn assert_above_the_output(items: &[Value]) {
    let message = place(items, |item| item["role"] == "user");
    let output = place(items, |item| item["role"] == "assistant");
    assert!(message < output, "{items:?}");
}

/// Sends a prompt to a pane that is idle, or whose agent still owes the answer to a configuration
/// change, and follows its message to the end of the turn, a restart and a native replay.
fn follow_a_message(attachments: &Value, configuration_pending: bool) {
    for echo in ["early", "late", "never"] {
        let mut held = Held::new(echo);
        let pane = held.pane.clone();
        let silence = held.rig.path.join("native/first-output.hold");
        fs::write(&silence, b"").unwrap();
        let changing = configuration_pending.then(|| {
            let id = held.client.send(
                "pane.config.set",
                json!({"paneId":pane,"configId":"model","value":"delayed-model",
                    "idempotencyKey":"model"}),
            );
            wait_until("the agent holds the configuration change", || {
                held.rig.path.join("native/config-waiting").exists()
            });
            id
        });
        let prompt = held.prompt(HELD_TURN, attachments);
        if let Some(id) = changing {
            assert_eq!(held.waiting(), std::slice::from_ref(&prompt), "echo {echo}");
            assert!(said(&transcript_items(&mut held.client, &pane)).is_empty());
            fs::write(held.rig.path.join("native/config-release"), b"").unwrap();
            let answer = held.client.wait(id);
            assert!(answer["error"].is_null(), "{answer}");
        }

        // The agent has said nothing yet: the row and the update that names the prompt are there.
        held.started(&prompt);
        let silent = transcript_items(&mut held.client, &pane);
        assert!(
            silent.iter().all(|item| item["role"] != "assistant"),
            "echo {echo}: {silent:?}"
        );
        assert_eq!(held.client.pane(&pane)["state"], "working");
        let message = said(&silent);
        assert_eq!(message.len(), 1, "echo {echo}: {message:?}");
        assert_eq!(message[0]["text"], HELD_TURN);
        assert_eq!(message[0]["promptId"], prompt);
        let files = message[0]["attachments"].as_array().map_or(0, Vec::len);
        assert_eq!(files, attachments.as_array().unwrap().len());
        assert!(held.waiting().is_empty());

        fs::remove_file(&silence).unwrap();
        wait_until("the agent thinks", || {
            transcript_items(&mut held.client, &pane)
                .iter()
                .any(|item| item["kind"] == "thought")
        });
        held.release();
        held.client.wait_state(&pane, "idle");
        let live = transcript_items(&mut held.client, &pane);
        assert_eq!(said(&live), message, "echo {echo}");
        assert_above_the_output(&live);

        // A client that connects later, and an engine that starts again, read the same rows.
        held.rig.kill_engine();
        held.rig.start();
        let reloaded = transcript_items(&mut held.rig.client(), &pane);
        assert_eq!(said(&reloaded), message, "echo {echo}");
        assert_above_the_output(&reloaded);

        let replayed = restart_and_wait_for_replay(&mut held.rig, &pane, &live);
        let again = said(&replayed);
        assert_eq!(again.len(), 1, "echo {echo}: {again:?}");
        assert_eq!(again[0]["text"], HELD_TURN);
        assert_above_the_output(&replayed);
    }
}

fn notes() -> Value {
    json!([{"kind":"text","name":"notes.md","mimeType":"text/markdown","bytes":"9",
        "data":STANDARD.encode("# Notes\n\n")}])
}

#[test]
fn a_message_to_an_idle_pane_is_in_the_transcript_before_the_agent_says_anything() {
    follow_a_message(&json!([]), false);
}

#[test]
fn a_message_with_a_file_is_in_the_transcript_before_the_agent_says_anything() {
    follow_a_message(&notes(), false);
}

#[test]
fn a_message_that_waited_for_a_configuration_change_is_in_the_transcript_when_its_turn_starts() {
    follow_a_message(&json!([]), true);
}

#[test]
fn a_message_with_a_file_that_waited_for_a_configuration_change_is_there_when_its_turn_starts() {
    follow_a_message(&notes(), true);
}

#[test]
fn a_queued_message_enters_the_transcript_when_its_turn_starts_and_not_before() {
    for echo in ["early", "late", "never"] {
        let mut held = Held::new(echo);
        let pane = held.pane.clone();
        let first = held.prompt(HELD_TURN, &json!([]));
        held.started(&first);
        let second = held.prompt("silent", &json!([]));
        assert_eq!(held.waiting(), std::slice::from_ref(&second), "echo {echo}");
        assert_eq!(said(&transcript_items(&mut held.client, &pane)).len(), 1);

        held.release();
        held.started(&second);
        // The second turn does not end by itself, so its end cannot bring the row.
        let messages = said(&transcript_items(&mut held.client, &pane));
        let prompts: Vec<_> = messages.iter().map(|item| &item["promptId"]).collect();
        assert_eq!(prompts, [&first, &second], "echo {echo}");
        assert!(held.waiting().is_empty());
        assert_eq!(held.client.pane(&pane)["state"], "working");
    }
}
