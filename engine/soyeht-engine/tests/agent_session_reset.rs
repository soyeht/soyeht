//! `pane.session.reset`: a person starts the conversation of a workspace's avatar pane over.
//! The pane stays, and its turn, queue and transcript go.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use serde_json::{Value, json};
use soyeht_protocol::{AttachmentRef, attachment::attachment_frames};

mod support;
use support::*;

fn prompt(client: &mut Client, pane: &str, text: &str, key: &str) -> Value {
    client.call(
        "pane.prompt",
        json!({"paneId":pane,"text":text,"idempotencyKey":key}),
    )
}

fn reset(client: &mut Client, pane: &str, key: &str) -> Value {
    client.call(
        "pane.session.reset",
        json!({"paneId":pane,"idempotencyKey":key}),
    )
}

/// The avatar pane of a new workspace, run by the fake agent.
fn chief(rig: &Rig) -> (Client, String) {
    rig.install_fake_harness_with(&[]);
    let mut client = rig.client();
    let workspace = client.call(
        "workspace.create",
        json!({"name":"Test","path":rig.path,"idempotencyKey":"workspace"}),
    )["workspace"]["workspaceId"]
        .clone();
    // What the avatar library checks of a picture: a PNG header with its size.
    let mut picture = b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR".to_vec();
    picture.extend_from_slice(&64_u32.to_be_bytes());
    picture.extend_from_slice(&48_u32.to_be_bytes());
    picture.extend_from_slice(&[1; 16]);
    let reference = AttachmentRef {
        attachment_id: uuid::Uuid::new_v4().to_string(),
        mime_type: "image/png".into(),
        name: "face.png".into(),
        bytes: picture.len().to_string(),
    };
    for frame in attachment_frames(&reference, &picture).unwrap() {
        frame.write_to(&mut client.socket).unwrap();
    }
    let avatar = client.call(
        "avatar.create",
        json!({"name":"Sabio","kind":"uploaded","picture":reference,"idempotencyKey":"avatar"}),
    )["avatar"]["avatarId"]
        .clone();
    let pane = client.call(
        "avatar.assign",
        json!({"workspaceId":workspace,"avatarId":avatar,"harness":"test-agent",
            "baseRevision":"0","idempotencyKey":"assign"}),
    )["paneId"]
        .as_str()
        .unwrap()
        .to_owned();
    ready(&mut client, &pane);
    (client, pane)
}

fn transcript(client: &mut Client, pane: &str) -> String {
    client.call("pane.transcript", json!({"paneId":pane}))["items"].to_string()
}

fn ready(client: &mut Client, pane: &str) {
    wait_until("the new session did not open", || {
        client.pane(pane)["phrase"] == "Agent session ready"
    });
}

#[test]
fn a_reset_conversation_opens_a_new_session_with_an_empty_transcript() {
    let rig = Rig::new();
    let (mut client, pane) = chief(&rig);
    prompt(&mut client, &pane, "first question", "first");
    wait_until("the prompt did not run", || {
        client.pane(&pane)["phrase"] == "Agent turn ended"
    });
    let before = client.pane(&pane);
    assert!(transcript(&mut client, &pane).contains("first question"));

    assert_eq!(reset(&mut client, &pane, "reset")["paneId"], pane.as_str());
    ready(&mut client, &pane);
    let after = client.pane(&pane);
    assert_eq!(transcript(&mut client, &pane), "[]");
    assert_eq!(after["state"], "idle", "{after}");
    assert_ne!(after["generation"], before["generation"], "{after}");

    // The same key again is the same reset, not a second one.
    assert_eq!(reset(&mut client, &pane, "reset")["paneId"], pane.as_str());
    assert_eq!(client.pane(&pane)["generation"], after["generation"]);

    prompt(&mut client, &pane, "second question", "second");
    wait_until("the prompt did not run in the new session", || {
        client.pane(&pane)["phrase"] == "Agent turn ended"
    });
    let items = transcript(&mut client, &pane);
    // The new session is told who it is again: the fake echoes all it received.
    assert!(items.contains("You are Sabio, the avatar agent"), "{items}");
    assert!(items.contains("second question"), "{items}");
    assert!(!items.contains("first question"), "{items}");
}

#[test]
fn a_reset_in_the_middle_of_a_turn_ends_it_and_drops_the_queued_messages() {
    let rig = Rig::new();
    let (mut client, pane) = chief(&rig);
    prompt(&mut client, &pane, "silent", "running");
    wait_until("the turn did not start", || {
        client.pane(&pane)["state"] == "working"
    });
    prompt(&mut client, &pane, "queued question", "queued");

    reset(&mut client, &pane, "reset");
    ready(&mut client, &pane);
    let after = client.pane(&pane);
    assert_eq!(after["state"], "idle", "{after}");
    assert_eq!(after["agent"]["queuePaused"], false, "{after}");
    let queue = client.call("pane.queue.list", json!({"paneId":pane}));
    assert_eq!(queue["items"], json!([]), "{queue}");
    assert_eq!(transcript(&mut client, &pane), "[]");

    prompt(&mut client, &pane, "hello", "after");
    wait_until("the pane took no message after the reset", || {
        client.pane(&pane)["phrase"] == "Agent turn ended"
    });
}

/// The permission questions the engine says are open.
fn open_questions(client: &mut Client) -> usize {
    let (_, parts) = client.snapshot();
    parts
        .iter()
        .filter(|part| part["section"] == "requests")
        .flat_map(|part| part["data"].as_array().unwrap())
        .filter(|request| request["kind"] == "permission")
        .count()
}

#[test]
fn a_reset_answers_the_question_the_turn_waits_on() {
    let rig = Rig::new();
    let (mut client, pane) = chief(&rig);
    // The session's first message carries the persona before it, and the fake agent asks only
    // for a message that begins with its word.
    prompt(&mut client, &pane, "hello", "first");
    wait_until("the prompt did not run", || {
        client.pane(&pane)["phrase"] == "Agent turn ended"
    });
    prompt(&mut client, &pane, "permission", "asking");
    wait_until("the agent did not ask", || open_questions(&mut client) == 1);

    assert_eq!(reset(&mut client, &pane, "reset")["paneId"], pane.as_str());
    ready(&mut client, &pane);
    assert_eq!(open_questions(&mut client), 0);
    assert_eq!(transcript(&mut client, &pane), "[]");
    assert_eq!(client.pane(&pane)["state"], "idle");

    prompt(&mut client, &pane, "hello", "after");
    wait_until("the pane took no message after the reset", || {
        client.pane(&pane)["phrase"] == "Agent turn ended"
    });
}

#[test]
fn only_an_avatar_panes_conversation_starts_over() {
    let rig = Rig::new();
    let (mut client, pane) = rig.agent();
    let refused = client.request(
        "pane.session.reset",
        json!({"paneId":pane,"idempotencyKey":"worker"}),
    );
    assert_eq!(
        refused["error"]["data"]["kind"], "invalid_params",
        "{refused}"
    );
}
