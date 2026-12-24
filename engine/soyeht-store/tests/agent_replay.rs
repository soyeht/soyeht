#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod support;

use serde_json::{Value, json};
use soyeht_protocol::{ToolCall, ToolStatus, TranscriptMessage, limits};
use soyeht_store::agents;
use support::{Profile, commit};

fn call(seq: u64, local_id: &str, id: &str, status: &str) -> TranscriptMessage {
    serde_json::from_value(json!({
        "localId": local_id, "generation": 1, "seq": seq.to_string(), "role": "assistant",
        "kind": "tool", "text": "", "complete": true,
        "tool": {"toolCallId": id, "title": "command", "status": status, "locations": []},
    }))
    .unwrap()
}

/// The transcript after a replay of `replayed` took the place of `stored`.
fn replayed_over(
    stored: &[TranscriptMessage],
    replayed: &[TranscriptMessage],
) -> Vec<TranscriptMessage> {
    let profile = Profile::new();
    let mut store = profile.store();
    support::seed_agent_panes(&mut store, &["p"]);
    commit(&mut store, "replay", |tx| {
        agents::save_runtime(tx, "p", 1, &json!({"phase":"Loading"}))?;
        for message in stored {
            agents::save_message(tx, "p", message)?;
        }
        for message in replayed {
            agents::stage_message(tx, "p", message)?;
        }
        agents::publish_replay(tx, "p", 1)
    });
    agents::transcript(&store, "p", None, 100).unwrap().items
}

fn statuses(items: &[TranscriptMessage]) -> Vec<Value> {
    items
        .iter()
        .map(|item| json!(item.tool.as_ref().unwrap().status))
        .collect()
}

#[test]
fn a_replay_keeps_a_cancelled_call_cancelled_by_its_id() {
    let stored = [
        call(1, "a", "stopped", "cancelled"),
        call(2, "b", "ran", "completed"),
        // One id for two calls, of which one ran to its end.
        call(3, "c", "reused", "completed"),
        call(4, "d", "reused", "cancelled"),
    ];
    let replayed = [
        call(5, "e", "stopped", "completed"),
        call(6, "f", "ran", "completed"),
        call(7, "g", "reused", "completed"),
        call(8, "h", "unknown", "failed"),
    ];
    let items = replayed_over(&stored, &replayed);
    assert_eq!(
        statuses(&items),
        ["cancelled", "completed", "completed", "failed"]
    );
    assert_eq!(items[0].local_id, "e", "the replay's own message is kept");
}

/// A replayed call that failed, its message filled to the limit through the field `fill` writes.
fn full_call(fill: impl Fn(&mut ToolCall, String)) -> TranscriptMessage {
    let mut full = call(2, "b", "stopped", "failed");
    let tool = full.tool.as_mut().unwrap();
    tool.content = Some(json!([]));
    fill(tool, String::new());
    let room = limits::TRANSCRIPT_MESSAGE_BYTES - serde_json::to_string(&full).unwrap().len();
    fill(full.tool.as_mut().unwrap(), "x".repeat(room));
    assert_eq!(
        serde_json::to_string(&full).unwrap().len(),
        limits::TRANSCRIPT_MESSAGE_BYTES
    );
    full
}

/// The tool call of the transcript after `full` was replayed over the same call, cancelled.
fn replayed_full(full: TranscriptMessage) -> ToolCall {
    let items = replayed_over(&[call(1, "a", "stopped", "cancelled")], &[full]);
    items.into_iter().next().unwrap().tool.unwrap()
}

#[test]
fn a_full_message_gives_up_its_output_to_stay_cancelled_and_keeps_its_content() {
    let tool = replayed_full(full_call(|tool, text| {
        tool.raw_output = Some(Value::String(text));
    }));
    assert_eq!(tool.status, ToolStatus::Cancelled);
    assert!(tool.raw_output.is_none());
    assert_eq!(tool.content, Some(json!([])));
}

#[test]
fn a_full_message_gives_up_its_content_when_the_output_is_not_enough() {
    let tool = replayed_full(full_call(|tool, text| {
        tool.content = Some(Value::String(text));
    }));
    assert_eq!(tool.status, ToolStatus::Cancelled);
    assert!(tool.content.is_none());
}

#[test]
fn a_message_with_nothing_to_give_up_stays_as_replayed_and_the_replay_is_published() {
    let tool = replayed_full(full_call(|tool, text| tool.title = text));
    assert_eq!(tool.status, ToolStatus::Failed);
}

#[test]
fn no_row_is_parsed_when_nothing_was_cancelled() {
    let profile = Profile::new();
    let mut store = profile.store();
    support::seed_agent_panes(&mut store, &["p"]);
    commit(&mut store, "load", |tx| {
        agents::save_runtime(tx, "p", 1, &json!({"phase":"Loading"}))
    });
    // Valid JSON that is no transcript message: parsing either row would fail the publication.
    let connection = profile.connection();
    for (table, id) in [("agent_transcript", "a"), ("agent_replay_transcript", "b")] {
        connection
            .execute(
                &format!(
                    "INSERT INTO {table}(pane_id,seq,local_id,generation,payload,bytes)
                     VALUES ('p',x'0000000000000001',?1,1,
                             '{{\"toolCallId\":\"c\",\"status\":\"completed\"}}',40)"
                ),
                [id],
            )
            .unwrap();
    }
    drop(connection);
    commit(&mut store, "replay", |tx| {
        agents::publish_replay(tx, "p", 1)
    });
}
