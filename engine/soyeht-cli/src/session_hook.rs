//! `soyeht __session-hook HARNESS [PAYLOAD]`: what a harness that runs in a terminal pane calls
//! from one of its hooks to say which session it is (contract 28, section 3).
//!
//! The payload is the hook's JSON, on standard input or, for a harness that passes it as an
//! argument, the last argument. It is read for two things only, the id of the session and the
//! path of its record, under the names the harnesses use; the engine decides what they mean.
//! The command speaks for the pane whose binding is in its environment (ADR 0165).

use crate::args::{invalid, rpc};
use serde_json::{Value, json};
use soyeht_cli::{Client, Result};
use soyeht_protocol::{PaneViewBindResult, method};
use std::io::{self, Read};

/// The most a hook's payload may be.
const MAX_PAYLOAD_BYTES: u64 = 64 * 1024;

/// How the harnesses name the id of a session in a hook's payload, first one present.
const SESSION_KEYS: &[&str] = &[
    "session_id",
    "sessionId",
    "conversation_id",
    "conversationId",
    "thread_id",
    "thread-id",
    "threadId",
];

/// How they name the path of its record.
const PATH_KEYS: &[&str] = &["transcript_path", "transcriptPath"];

pub fn session_hook(client: &mut Client, harness: &str, argument: Option<&str>) -> Result<Value> {
    let payload = match argument {
        Some(argument) => argument.as_bytes().to_vec(),
        None => {
            let mut bytes = Vec::new();
            io::stdin()
                .take(MAX_PAYLOAD_BYTES + 1)
                .read_to_end(&mut bytes)?;
            bytes
        }
    };
    if payload.len() as u64 > MAX_PAYLOAD_BYTES {
        return Err(invalid("Hook input exceeds its bound"));
    }
    let payload: Value = serde_json::from_slice(&payload)?;
    // An event that carries no session (some hooks do not) has nothing to say.
    let Some(told) = told(harness, &payload) else {
        return Ok(json!({}));
    };
    rpc::<PaneViewBindResult>(client, method::PANE_VIEW_BIND, told)?;
    // Command hooks read an empty JSON object as "no change to the turn".
    Ok(json!({}))
}

/// The parameters of `pane.view.bind` a hook's payload gives, when it names a session.
fn told(harness: &str, payload: &Value) -> Option<Value> {
    let text = |keys: &[&str]| {
        keys.iter()
            .find_map(|key| payload[*key].as_str())
            .filter(|text| !text.is_empty())
    };
    let session = text(SESSION_KEYS)?;
    let mut told = json!({"harness": harness, "sessionId": session});
    if let Some(path) = text(PATH_KEYS) {
        told["transcriptPath"] = json!(path);
    }
    Some(told)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_harness_names_its_session_in_its_own_way() {
        for (payload, session) in [
            (
                json!({"session_id": "s1", "transcript_path": "/r/s1.jsonl"}),
                "s1",
            ),
            (json!({"conversation_id": "c1"}), "c1"),
            (
                json!({"thread-id": "t1", "type": "agent-turn-complete"}),
                "t1",
            ),
            (json!({"sessionId": "x"}), "x"),
        ] {
            let told = told("registry.some", &payload).unwrap();
            assert_eq!(told["sessionId"], session);
            assert_eq!(told["harness"], "registry.some");
        }
        let with_path = told(
            "h",
            &json!({"session_id": "s1", "transcript_path": "/r/s1.jsonl"}),
        );
        assert_eq!(with_path.unwrap()["transcriptPath"], "/r/s1.jsonl");
    }

    #[test]
    fn a_payload_without_a_session_says_nothing() {
        assert!(told("h", &json!({"hook_event_name": "Stop"})).is_none());
        assert!(told("h", &json!({"session_id": ""})).is_none());
        assert!(told("h", &json!({"session_id": 7})).is_none());
    }
}
