//! `soyeht __session-hook HARNESS [PAYLOAD]`: what a harness that runs in a terminal pane calls
//! from one of its hooks to say which session it is (contract 28, section 3).
//!
//! The payload is the hook's JSON, on standard input or, for a harness that passes it as an
//! argument, the last argument. It is read for two things only, the id of the session and the
//! path of its record, under the names the harnesses use; the engine decides what they mean.
//! The hooks of a harness's question dialog (the dialog is shown, the dialog is over) are the same
//! command: it tells the engine so (`pane.view.ask`, contract 28, section 7) instead of a session.
//! The command speaks for the pane whose binding is in its environment (ADR 0165).

use crate::args::{invalid, rpc};
use serde_json::{Value, json};
use soyeht_cli::{Client, Error, Result};
use soyeht_platform::log;
use soyeht_protocol::{
    PaneViewAskEvent, PaneViewAskParams, PaneViewAskResult, PaneViewBindParams, PaneViewBindResult,
    handshake::HOOK_DEADLINE, method,
};
use std::{
    io::{self, Read},
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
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
    /// The hook events that say the harness's dialog is shown and that it is over, when the
    /// harness's hook says them (`hook_event_name`).
    dialog: Dialog,
}

/// The events of a harness's question dialog.
struct Dialog {
    asked: &'static [&'static str],
    settled: &'static [&'static str],
    /// The events of a tool or a subagent that starts: the harness is at work, and no question is
    /// over.
    working: &'static [&'static str],
}

/// A harness whose hooks say nothing of a dialog.
const NO_DIALOG: Dialog = Dialog {
    asked: &[],
    settled: &[],
    working: &[],
};

/// The event a harness runs as a turn ends and it goes back to its input prompt.
const TURN_END: &str = "Stop";

/// The hooks of Claude Code and Codex name the same events for the dialog: `PermissionRequest`
/// when it is shown, and the tool that ran, the turn that ended or the prompt the person sent
/// when it is over.
const HOOKED_DIALOG: Dialog = Dialog {
    asked: &["PermissionRequest"],
    settled: &[
        "PostToolUse",
        "PostToolUseFailure",
        "Stop",
        "UserPromptSubmit",
    ],
    // Codex has no hook for these installed (`CODEX_HOOK_EVENTS` of the engine), so none reaches it.
    working: &["PreToolUse", "SubagentStart"],
};

/// The fields of the payload that say what a tool is asked to do, the first present first.
const SUMMARY_FIELDS: &[&str] = &["command", "file_path", "path", "url", "pattern", "query"];

/// The most characters of a summary and of a tool's name the command tells (the wire's bounds of
/// 1024 and 128); the view keeps a line of the summary, and a longer one is told as `truncated`.
const SUMMARY_CHARS: usize = 1024;
const TOOL_CHARS: usize = 32;
/// The most of a session start's `source` (the wire's bound); a longer word is none.
const SOURCE_CHARS: usize = 32;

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
    dialog: NO_DIALOG,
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
            dialog: HOOKED_DIALOG,
        },
    ),
    (
        "registry.codex-acp",
        Fields {
            session: &["session_id"],
            path: &["transcript_path"],
            dialog: HOOKED_DIALOG,
        },
    ),
    (
        "registry.gemini",
        Fields {
            session: &["session_id"],
            path: &["transcript_path"],
            dialog: NO_DIALOG,
        },
    ),
    (
        "registry.cursor",
        Fields {
            session: &["conversation_id", "session_id"],
            path: &["transcript_path"],
            dialog: NO_DIALOG,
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
    // The hooks of a question dialog say whether it is shown, not which session this is.
    if let Some(asked) = question(harness, &payload) {
        rpc::<PaneViewAskResult>(client, method::PANE_VIEW_ASK, serde_json::to_value(asked)?)?;
        return Ok(json!({}));
    }
    // An event that carries no session (some hooks do not) has nothing to say.
    let Some(told) = told(harness, &payload) else {
        return Ok(json!({}));
    };
    client.retry_the_bind();
    rpc::<PaneViewBindResult>(client, method::PANE_VIEW_BIND, serde_json::to_value(told)?)?;
    // Command hooks read an empty JSON object as "no change to the turn".
    Ok(json!({}))
}

/// Set by whoever answers the harness first: the hook as it ends, or its deadline.
static ANSWERED: AtomicBool = AtomicBool::new(false);

/// Whether the caller is the one that answers the harness.
pub fn answers() -> bool {
    !ANSWERED.swap(true, Ordering::SeqCst)
}

/// Ends the process before its harness would, whatever the hook waits for: the harness sees a hook
/// that did nothing, and the log says why.
pub fn end_by_the_deadline() {
    std::thread::spawn(|| {
        std::thread::sleep(HOOK_DEADLINE);
        if answers() {
            log::event("cli.session_hook_ended", &[("kind", "deadline")]);
            println!("{{}}");
            std::process::exit(0);
        }
    });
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

/// The parameters of `pane.view.ask` a hook's payload gives, when the event is one of the
/// harness's question dialog. A tool's own events carry the tool and what it was asked to do (the
/// event after the tool ran does), which tells the engine which question is over; the others
/// (a turn ended, a prompt was sent) end whatever is held.
fn question(harness: &str, payload: &Value) -> Option<PaneViewAskParams> {
    let name = payload["hook_event_name"].as_str()?;
    let dialog = &fields(harness).dialog;
    let event = if dialog.asked.contains(&name) {
        PaneViewAskEvent::Asked
    } else if dialog.settled.contains(&name) {
        PaneViewAskEvent::Settled
    } else if dialog.working.contains(&name) {
        PaneViewAskEvent::Working
    } else {
        return None;
    };
    // A start says only that the harness is at work: it names no question.
    let named = event != PaneViewAskEvent::Working;
    let input = &payload["tool_input"];
    let summary = SUMMARY_FIELDS
        .iter()
        .find_map(|key| input[*key].as_str())
        .filter(|_| named);
    Some(PaneViewAskParams {
        harness: harness.to_owned(),
        event,
        tool: payload["tool_name"]
            .as_str()
            .filter(|_| named)
            .map(|name| name.chars().take(TOOL_CHARS).collect()),
        summary: summary.map(|text| text.chars().take(SUMMARY_CHARS).collect()),
        // A summary the command cut is one the person is not shown whole.
        truncated: summary
            .is_some_and(|text| text.chars().count() > SUMMARY_CHARS)
            .then_some(true),
        turn_ended: (name == TURN_END).then_some(true),
    })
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
        source: text(&["source"])
            .filter(|source| source.len() <= SOURCE_CHARS)
            .map(str::to_owned),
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
            assert_eq!(told.source.as_deref(), payload["source"].as_str());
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

    /// The payloads of the dialog hooks the programs themselves sent (ADR 0194, "How each harness
    /// tells its question"), with the values replaced.
    #[test]
    fn the_hook_that_shows_a_dialog_asks_and_the_ones_after_it_settle() {
        for harness in ["registry.claude-acp", "registry.codex-acp"] {
            let payload = json!({"session_id":"s1","hook_event_name":"PermissionRequest",
                "tool_name":"Bash","tool_input":{"command":"touch ./probe-file","description":"d"}});
            let asked = question(harness, &payload).unwrap();
            assert_eq!(asked.event, PaneViewAskEvent::Asked);
            assert_eq!(asked.tool.as_deref(), Some("Bash"));
            assert_eq!(asked.summary.as_deref(), Some("touch ./probe-file"));
            for event in ["PostToolUse", "Stop", "UserPromptSubmit"] {
                let payload = json!({"session_id":"s1","hook_event_name":event});
                let settled = question(harness, &payload).unwrap();
                assert_eq!(settled.event, PaneViewAskEvent::Settled, "{event}");
                assert!(settled.tool.is_none() && settled.summary.is_none());
                // Only the end of a turn says the harness is back at its prompt.
                assert_eq!(settled.turn_ended, (event == "Stop").then_some(true));
            }
            // A tool or a subagent that starts says the harness is at work, and ends nothing.
            for event in ["PreToolUse", "SubagentStart"] {
                let payload = json!({"session_id":"s1","hook_event_name":event,
                    "tool_name":"Bash","tool_input":{"command":"ls"}});
                let working = question(harness, &payload).unwrap();
                assert_eq!(working.event, PaneViewAskEvent::Working, "{event}");
                assert!(working.tool.is_none() && working.summary.is_none());
                assert_eq!(working.turn_ended, None);
            }
            // The event after the tool ran says which tool and line it was.
            let ran = json!({"hook_event_name":"PostToolUse","tool_name":"Bash",
                "tool_input":{"command":"touch ./probe-file"},"tool_use_id":"t1"});
            let settled = question(harness, &ran).unwrap();
            assert_eq!(settled.event, PaneViewAskEvent::Settled);
            assert_eq!(settled.tool.as_deref(), Some("Bash"));
            assert_eq!(settled.summary.as_deref(), Some("touch ./probe-file"));
            assert_eq!(settled.truncated, None);
        }
        // What names a file, not a command, is the summary of a write; a long one is cut and said
        // to be.
        let write = json!({"hook_event_name":"PermissionRequest","tool_name":"Write",
            "tool_input":{"file_path":"x".repeat(5000),"content":"c"}});
        let asked = question("registry.claude-acp", &write).unwrap();
        assert_eq!(asked.summary.unwrap().chars().count(), SUMMARY_CHARS);
        assert_eq!(asked.truncated, Some(true));
    }

    #[test]
    fn an_event_that_is_not_of_a_dialog_is_not_one_and_a_harness_without_one_has_none() {
        let start = json!({"session_id":"s1","hook_event_name":"SessionStart"});
        assert!(question("registry.claude-acp", &start).is_none());
        // A harness whose hook does not say the dialog is shown is never asked for one.
        let asked = json!({"hook_event_name":"PermissionRequest","tool_name":"Bash"});
        for harness in ["registry.gemini", "registry.cursor", "registry.unknown"] {
            assert!(question(harness, &asked).is_none(), "{harness}");
        }
        assert!(question("registry.claude-acp", &json!({"session_id":"s1"})).is_none());
    }

    #[test]
    fn a_payload_without_a_session_says_nothing() {
        assert!(told("h", &json!({"hook_event_name": "Stop"})).is_none());
        assert!(told("h", &json!({"session_id": ""})).is_none());
        assert!(told("h", &json!({"session_id": 7})).is_none());
    }
}
