//! `soyeht __session-hook HARNESS [PAYLOAD]`: what a harness that runs in a terminal pane calls
//! from one of its hooks to say which session it is (contract 28, section 3).
//!
//! The payload is the hook's JSON, on standard input or, for a harness that passes it as an
//! argument, the last argument. It is read for two things only, the id of the session and the
//! path of its record, under the names the harnesses use; the engine decides what they mean.
//! The command speaks for the pane whose binding is in its environment (ADR 0165).

use crate::args::{invalid, rpc};
use serde_json::{Value, json};
use soyeht_cli::{Client, Error, Result};
use soyeht_platform::log;
use soyeht_protocol::{PaneViewBindParams, PaneViewBindResult, method};
use std::{
    io::{self, Read},
    path::Path,
};

/// The log file of the hook command, rotated by the platform's log.
const LOG_FILE: &str = "cli.log";

/// The most a hook's payload may be.
const MAX_PAYLOAD_BYTES: u64 = 64 * 1024;

/// How one harness names, in the payload of the hook it calls, the id of its session and the path
/// of its record, the first key present first. Each was read from the harness's own hook input
/// (ADR 0194, "How each harness tells its session").
struct Fields {
    session: &'static [&'static str],
    path: &'static [&'static str],
}

/// A harness that is not listed (one the person wired by hand, for instance) names its session
/// in one of the ways the listed ones do.
const OTHER: Fields = Fields {
    session: &[
        "session_id",
        "sessionId",
        "conversation_id",
        "conversationId",
        "thread_id",
        "thread-id",
        "threadId",
    ],
    path: &["transcript_path", "transcriptPath"],
};

/// The fields of the hook payloads of the harnesses Soyeht starts with a hook. Cursor's
/// `session_id` is optional and is not the id of the chat its record is named by, so the chat's
/// own `conversation_id` comes first.
const FIELDS: &[(&str, Fields)] = &[
    (
        "registry.claude-acp",
        Fields {
            session: &["session_id"],
            path: &["transcript_path"],
        },
    ),
    (
        "registry.codex-acp",
        Fields {
            session: &["session_id"],
            path: &["transcript_path"],
        },
    ),
    (
        "registry.gemini",
        Fields {
            session: &["session_id"],
            path: &["transcript_path"],
        },
    ),
    (
        "registry.cursor",
        Fields {
            session: &["conversation_id", "session_id"],
            path: &["transcript_path"],
        },
    ),
];

fn fields(harness: &str) -> &'static Fields {
    FIELDS
        .iter()
        .find(|(id, _)| *id == harness)
        .map_or(&OTHER, |(_, fields)| fields)
}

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
    rpc::<PaneViewBindResult>(client, method::PANE_VIEW_BIND, serde_json::to_value(told)?)?;
    // Command hooks read an empty JSON object as "no change to the turn".
    Ok(json!({}))
}

/// The file the hook command's own log lines go to, in the profile's `logs` folder: a harness
/// shows its person nothing of a hook that ends quietly, so this is the only trace of why one did.
pub fn keep_log(directory: &Path) {
    if let Err(error) = log::to_file(&directory.join("logs").join(LOG_FILE)) {
        log::failure("cli.log_file_failed", &error);
    }
}

/// What a hook that cannot say its session does: it logs the kind of what stopped it, in the file
/// of [`keep_log`] as well as on standard error, and ends quietly, because a harness shows its
/// person an error for a hook that fails, at every start, resume and clear, and a pane with no
/// usable binding (a program of no pane, a process that is not the pane's current one, an engine
/// that is not there or does not take it) is not theirs to fix.
pub fn ended_quietly(error: &Error) {
    let mut refused = String::new();
    let kind = match error {
        Error::MissingPaneBinding => "no_binding",
        Error::PaneBindingNotCurrent => "binding_not_current",
        Error::Remote(remote) => {
            // The engine's own word for why it refused, so a refusal can be told from another.
            refused = match serde_json::to_value(&remote.data.kind) {
                Ok(Value::String(kind)) => kind,
                _ => "unknown".to_owned(),
            };
            "refused"
        }
        Error::EngineUnavailable(_) => "engine_unavailable",
        _ => "failed",
    };
    let mut fields = vec![("kind", kind)];
    if kind == "refused" {
        fields.push(("error_kind", refused.as_str()));
    }
    log::event("cli.session_hook_ended", &fields);
}

/// The parameters of `pane.view.bind` a hook's payload gives, when it names a session.
fn told(harness: &str, payload: &Value) -> Option<PaneViewBindParams> {
    // A harness says "no path yet" with an empty string or a null (its record is not written).
    let text = |keys: &[&str]| {
        keys.iter()
            .find_map(|key| payload[*key].as_str())
            .filter(|text| !text.is_empty())
    };
    let fields = fields(harness);
    let session = text(fields.session)?;
    Some(PaneViewBindParams {
        harness: harness.to_owned(),
        session_id: session.to_owned(),
        transcript_path: text(fields.path).map(str::to_owned),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The payloads the harnesses' own hooks were seen to send (ADR 0194, "How each harness tells
    /// its session"), with the values replaced.
    #[test]
    fn each_harness_names_its_session_in_the_way_its_hook_does() {
        for (harness, payload, session, path) in [
            (
                "registry.claude-acp",
                json!({"session_id":"s1","transcript_path":"/h/.claude/projects/p/s1.jsonl",
                    "cwd":"/w","hook_event_name":"SessionStart","source":"startup"}),
                "s1",
                Some("/h/.claude/projects/p/s1.jsonl"),
            ),
            (
                "registry.codex-acp",
                json!({"session_id":"t1","transcript_path":"/h/.codex/sessions/rollout-t1.jsonl",
                    "cwd":"/w","hook_event_name":"SessionStart","model":"m",
                    "permission_mode":"default","source":"startup"}),
                "t1",
                Some("/h/.codex/sessions/rollout-t1.jsonl"),
            ),
            (
                "registry.gemini",
                json!({"session_id":"g1","transcript_path":"/h/.gemini/tmp/w/chats/session-g1.jsonl",
                    "cwd":"/w","hook_event_name":"SessionStart","timestamp":"t","source":"startup"}),
                "g1",
                Some("/h/.gemini/tmp/w/chats/session-g1.jsonl"),
            ),
            // The chat's own id, not the optional session id, names Cursor's record.
            (
                "registry.cursor",
                json!({"conversation_id":"c1","session_id":"other","generation_id":"x",
                    "hook_event_name":"sessionStart","workspace_roots":["/w"]}),
                "c1",
                None,
            ),
        ] {
            let told = told(harness, &payload).unwrap();
            assert_eq!(told.harness, harness);
            assert_eq!(told.session_id, session);
            assert_eq!(told.transcript_path.as_deref(), path);
        }
    }

    #[test]
    fn a_path_a_harness_has_not_got_yet_is_no_path() {
        // Gemini says an empty string while its record is not written; Codex says null.
        for path in [json!(""), json!(null)] {
            let told = told(
                "registry.gemini",
                &json!({"session_id":"g1","transcript_path":path}),
            )
            .unwrap();
            assert_eq!(told.transcript_path, None);
        }
    }

    #[test]
    fn a_harness_the_list_does_not_know_names_its_session_in_one_of_the_usual_ways() {
        for (payload, session) in [
            (json!({"session_id": "s1"}), "s1"),
            (json!({"conversation_id": "c1"}), "c1"),
            (
                json!({"thread-id": "t1", "type": "agent-turn-complete"}),
                "t1",
            ),
            (json!({"sessionId": "x"}), "x"),
        ] {
            let told = told("registry.some", &payload).unwrap();
            assert_eq!(told.session_id, session);
            assert_eq!(told.harness, "registry.some");
        }
    }

    #[test]
    fn a_payload_without_a_session_says_nothing() {
        assert!(told("h", &json!({"hook_event_name": "Stop"})).is_none());
        assert!(told("h", &json!({"session_id": ""})).is_none());
        assert!(told("h", &json!({"session_id": 7})).is_none());
    }
}
