#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod support;

use serde_json::{Value, json};
use soyeht_protocol::{TranscriptMessage, limits};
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

#[test]
fn a_full_message_gives_up_its_output_to_stay_cancelled() {
    let mut full = call(2, "b", "stopped", "failed");
    full.tool.as_mut().unwrap().raw_output = Some(Value::String(String::new()));
    let room = limits::TRANSCRIPT_MESSAGE_BYTES - serde_json::to_string(&full).unwrap().len();
    full.tool.as_mut().unwrap().raw_output = Some(Value::String("x".repeat(room)));
    assert_eq!(
        serde_json::to_string(&full).unwrap().len(),
        limits::TRANSCRIPT_MESSAGE_BYTES
    );
    let items = replayed_over(&[call(1, "a", "stopped", "cancelled")], &[full]);
    assert_eq!(statuses(&items), ["cancelled"]);
    assert!(items[0].tool.as_ref().unwrap().raw_output.is_none());
}
