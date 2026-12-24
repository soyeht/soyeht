//! What a pane reports while its agent session is open but no turn runs, and what a cancel does
//! then: with nothing about to start, and with a message whose turn has not begun.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use serde_json::{Value, json};
use std::{thread, time::Duration};

#[path = "support/disk_gate.rs"]
mod disk_gate;
mod support;
use disk_gate::Gate;
use support::*;

#[test]
fn a_pane_with_an_open_session_is_idle_before_its_first_prompt() {
    let rig = Rig::new();
    let (mut client, pane) = rig.agent();
    let view = client.pane(&pane);
    assert_eq!(view["state"], "idle", "{view}");
    assert_eq!(view["phrase"], "Agent session ready");
    let listed = client
        .section("panes")
        .into_iter()
        .find(|item| item["paneId"] == pane.as_str())
        .unwrap();
    assert_eq!(listed["state"], "idle", "{listed}");
}

#[test]
fn cancelling_an_idle_pane_does_not_pause_its_queue() {
    let rig = Rig::new();
    let (mut client, pane) = rig.agent();
    let cancelled = client.call(
        "pane.cancel",
        json!({"paneId":pane,"idempotencyKey":"cancel-idle"}),
    );
    assert_eq!(cancelled["cancelling"], false, "{cancelled}");
    assert_eq!(
        client.call("pane.queue.list", json!({"paneId":pane}))["paused"],
        false
    );
    assert_eq!(client.pane(&pane)["agent"]["queuePaused"], false);

    // The queue still runs the next prompt without an explicit resume.
    client.call(
        "pane.prompt",
        json!({"paneId":pane,"text":"hello","idempotencyKey":"after-idle-cancel"}),
    );
    wait_until("the prompt did not run", || {
        client.pane(&pane)["phrase"] == "Agent turn ended"
    });
}

/// An adapter can announce its commands before the answer to `session/new` and after the
/// answer to the probe's `session/set_config_option`. The pane has no session identity to match
/// such an update against, and the update is no reason to stop the agent.
#[test]
fn an_update_before_the_session_identity_does_not_stop_the_pane() {
    let rig = Rig::new();
    let (mut client, pane) = rig.agent_with(&["--updates-around-results"]);
    let view = client.pane(&pane);
    assert_eq!(view["state"], "idle", "{view}");
    // The fake announces its commands only before the answer to `session/new`, so they are in
    // the pane because the engine held that update and applied it once the session was named.
    let commands = client.call("pane.commands.list", json!({"paneId":pane}));
    assert!(
        commands["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|command| command["name"] == "fake-status"),
        "{commands}"
    );
    // The first run of an agent version restarts the process after its probe; an update that
    // arrives between the probe's end and the restart has no session to belong to either.
    thread::sleep(Duration::from_millis(500));
    let view = client.pane(&pane);
    assert_eq!(view["state"], "idle", "{view}");
    client.call(
        "pane.prompt",
        json!({"paneId":pane,"text":"hello","idempotencyKey":"after-early-update"}),
    );
    wait_until("the prompt did not run", || {
        client.pane(&pane)["phrase"] == "Agent turn ended"
    });
}

/// Whether the wake lock is held, why it is not, and whether its release has a time.
fn wake_lock(client: &mut Client) -> (Value, Value, bool) {
    let status = client.call("power.status", json!({}));
    let release = status["releaseAt"].is_string();
    (
        status["state"].clone(),
        status["pausedReason"].clone(),
        release,
    )
}

/// A person presses Stop before the turn of the message has begun. The gate holds the read of the
/// message's file, so the message is still the next one of the queue when the cancel comes.
#[test]
fn a_cancel_before_the_turn_begins_stops_the_message_and_lets_the_computer_sleep() {
    let rig = Rig::with_environment(&[("SOYEHT_TEST_KEEP_AWAKE_GRACE_MS", "300")]);
    let (mut client, pane) = rig.agent();
    let mut watcher = rig.subscribed_client();
    let session = client.pane(&pane)["agent"]["sessionId"].clone();
    for key in ["power.keepAwakeOnlyWhileAgentsWork", "power.keepAwake"] {
        client.call(
            "settings.set",
            json!({"key":key,"value":true,"idempotencyKey":key}),
        );
    }
    let gate = Gate::close(&rig, "session/prompt");
    let sent = client.call(
        "pane.prompt",
        json!({"paneId":pane,"text":"with a file","idempotencyKey":"with-a-file",
            "attachments":[{"kind":"text","name":"notes.md","mimeType":"text/markdown",
                "bytes":"5","data":"bm90ZXM="}]}),
    );
    gate.wait_for(1);
    wait_until("the lock was not taken for the message", || {
        wake_lock(&mut client) == (json!("held"), Value::Null, false)
    });

    let answer = client.call(
        "pane.cancel",
        json!({"paneId":pane,"idempotencyKey":"stop"}),
    );

    assert_eq!(answer["cancelling"], true, "{answer}");
    assert_eq!(answer["promptId"], sent["promptId"], "{answer}");
    let ended = watcher.wait_for_notification("pane.turn_ended", |_| true);
    assert_eq!(ended["promptId"], sent["promptId"]);
    assert_eq!(ended["stopReason"], "cancelled");
    wait_until("the lock was not let go", || {
        wake_lock(&mut client) == (json!("paused"), json!("no_agent_working"), false)
    });
    let said: Vec<Value> = transcript_items(&mut client, &pane)
        .iter()
        .map(|item| item["text"].clone())
        .collect();
    assert_eq!(said, ["with a file", "Turn cancelled by the user."]);
    let view = client.pane(&pane);
    assert_eq!(view["state"], "idle", "{view}");
    assert_eq!(view["agent"]["queue"], json!([]), "{view}");

    // The file is read at last, and its message is gone: the agent gets only the next one.
    drop(gate);
    client.call(
        "pane.prompt",
        json!({"paneId":pane,"text":"hello","idempotencyKey":"after-stop"}),
    );
    watcher.wait_for_notification("pane.turn_ended", |ended| ended["stopReason"] == "end_turn");
    let history = rig.native_session(session.as_str().unwrap())["history"].clone();
    let asked: Vec<&Value> = history.as_array().unwrap().iter().map(|t| &t[0]).collect();
    assert_eq!(asked, ["hello"]);
}
