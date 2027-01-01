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
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};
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
    /// The events of a tool that ran, which end the question of that call.
    ran: &'static [&'static str],
    /// The events of a turn that ended or began, which end whatever is held.
    ended: &'static [&'static str],
    /// Set when the event that says the dialog is a notification, which holds the dialog's
    /// details in place of the tool's name and input.
    notice: Option<Notice>,
    /// The events of a tool or a subagent that starts: the harness is at work, and no question is
    /// over.
    working: &'static [&'static str],
}

impl Dialog {
    fn has(&self, event: &str) -> bool {
        [self.asked, self.ran, self.ended, self.working]
            .iter()
            .any(|events| events.contains(&event))
    }
}

/// The notification of a harness's dialog.
struct Notice {
    /// Its `notification_type`: another one is no dialog.
    permission: &'static str,
    /// The kinds of its details that are a tool's whose dialog the engine knows, each with the
    /// tool's name; another kind is told by its own name.
    tools: &'static [(&'static str, &'static str)],
    /// The fields of the details that say what is asked, the first present first.
    summary: &'static [&'static str],
}

/// A harness whose hooks say nothing of a dialog.
const NO_DIALOG: Dialog = Dialog {
    asked: &[],
    ran: &[],
    ended: &[],
    notice: None,
    working: &[],
};

/// The event Claude Code and Codex run as a prompt is submitted from their input line.
const PROMPT_SENT: &str = "UserPromptSubmit";

/// The events a harness runs as a turn ends and it goes back to its input prompt: the second is
/// Claude Code's for a turn that an API error ended.
const TURN_ENDS: &[&str] = &["Stop", "StopFailure"];

/// The hooks of Claude Code and Codex name the same events for the dialog: `PermissionRequest`
/// when it is shown, and the tool that ran, the turn that ended or the prompt the person sent
/// when it is over.
const HOOKED_DIALOG: Dialog = Dialog {
    asked: &["PermissionRequest"],
    ran: &["PostToolUse", "PostToolUseFailure"],
    ended: &["Stop", "StopFailure", "UserPromptSubmit"],
    notice: None,
    // Codex has no hook for these installed (`CODEX_HOOK_EVENTS` of the engine), so none reaches it.
    working: &["PreToolUse", "SubagentStart"],
};

/// The fields of the payload that say what a tool is asked to do, the first present first.
const SUMMARY_FIELDS: &[&str] = &["command", "file_path", "path", "url", "pattern", "query"];

/// Gemini CLI says its dialog by a `Notification` with the details of the dialog and no tool
/// name: the details of the kind `exec` are its shell tool's, the one whose dialog the engine
/// knows.
const GEMINI_DIALOG: Dialog = Dialog {
    asked: &["Notification"],
    ran: &["AfterTool"],
    // `BeforeAgent` comes once for a prompt of the person, before the model is asked: a decline
    // sends neither other event, and no dialog of the turn before is left to be shown.
    ended: &["AfterAgent", "BeforeAgent"],
    notice: Some(Notice {
        permission: "ToolPermission",
        tools: &[("exec", "run_shell_command")],
        summary: &["command", "filePath", "toolName", "prompt", "title"],
    }),
    working: &[],
};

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
            dialog: GEMINI_DIALOG,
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

enum Action {
    Ask(PaneViewAskParams),
    Bind(PaneViewBindParams),
    None,
}

fn decide(harness: &str, argument: Option<&str>) -> (Action, Option<Error>) {
    let mut payload = Vec::new();
    let read = match argument {
        Some(argument) => {
            payload.extend_from_slice(argument.as_bytes());
            Ok(payload.len())
        }
        None => io::stdin()
            .take(MAX_PAYLOAD_BYTES + 1)
            .read_to_end(&mut payload),
    };
    let whole = match read {
        Ok(_) => parse(&payload),
        Err(error) => Err(error.into()),
    };
    let payload = match whole {
        Ok(whole) => whole,
        Err(error) => {
            // A question that may have been in it is told as one that cannot be shown.
            let action = unread(harness, &payload).map_or(Action::None, Action::Ask);
            return (action, Some(error));
        }
    };
    // The hooks of a question dialog say whether it is shown, not which session this is.
    let dialog = &fields(harness).dialog;
    if payload["hook_event_name"]
        .as_str()
        .is_some_and(|event| dialog.has(event))
    {
        let action = question(harness, &payload).map_or(Action::None, Action::Ask);
        return (action, None);
    }
    // An event that carries no session (some hooks do not) has nothing to say.
    let action = told(harness, &payload).map_or(Action::None, Action::Bind);
    (action, None)
}

fn connect(directory: &Path, binding: &str, bind: bool) -> Result<Client> {
    Client::connect_session_hook(directory, binding, bind).map_err(|error| {
        let error = error.for_pane_binding();
        match error {
            Error::Remote(_) | Error::PaneBindingNotCurrent => error,
            other => Error::EngineUnavailable(Box::new(other)),
        }
    })
}

pub fn execute(directory: &Path, binding: &str, args: &[String]) -> Result<Value> {
    let (harness, argument) = match args
        .iter()
        .map(String::as_str)
        .collect::<Vec<_>>()
        .as_slice()
    {
        [harness] => (*harness, None),
        [harness, payload] => (*harness, Some(*payload)),
        _ => return Err(Error::InvalidArguments(crate::commands::USAGE.into())),
    };
    let (action, error) = decide(harness, argument);
    match action {
        Action::Ask(asked) => {
            let mut client = connect(directory, binding, false)?;
            tell_question(&mut client, asked)?;
        }
        Action::Bind(told) => {
            let mut client = connect(directory, binding, true)?;
            rpc::<PaneViewBindResult>(
                &mut client,
                method::PANE_VIEW_BIND,
                serde_json::to_value(told)?,
            )?;
        }
        Action::None => {}
    }
    match error {
        Some(error) => Err(error),
        // Command hooks read an empty JSON object as "no change to the turn".
        None => Ok(json!({})),
    }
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
            // ignored: a hook always exits 0 even if stdout is closed or unwritable
            let _ = soyeht_cli::write_line("{}");
            std::process::exit(0);
        }
    });
}

fn tell_question(client: &mut Client, asked: PaneViewAskParams) -> Result<()> {
    rpc::<PaneViewAskResult>(client, method::PANE_VIEW_ASK, serde_json::to_value(asked)?).map(drop)
}

/// The payload as its JSON, when it is within its bound.
fn parse(payload: &[u8]) -> Result<Value> {
    if payload.len() as u64 > MAX_PAYLOAD_BYTES {
        return Err(invalid("Hook input exceeds its bound"));
    }
    Ok(serde_json::from_slice(payload)?)
}

/// What a hook whose payload cannot be read whole tells the engine, for a harness with a dialog,
/// from the members that came whole (the harnesses write the event's name and the call before what
/// the tool returned). A turn's event, and a tool's whose call is whole, end their question as
/// ever, and the start of a tool still says the harness is at work. What may have been a question is told as one with no line, which has no answers and
/// leaves none to the ones told around it (contract 28, section 7). Another event says nothing.
fn unread(harness: &str, payload: &[u8]) -> Option<PaneViewAskParams> {
    let dialog = &fields(harness).dialog;
    if dialog.asked.is_empty() {
        return None;
    }
    let members = leading(payload);
    let event = members.get("hook_event_name").and_then(Value::as_str);
    // A tool's end names its call by both: with one missing it could read as a turn's end.
    let call = ["tool_name", "tool_input"]
        .iter()
        .all(|name| members.contains_key(*name));
    let tells = event.is_some_and(|event| {
        dialog.ended.contains(&event)
            || dialog.working.contains(&event)
            || (dialog.ran.contains(&event) && call)
    });
    let other = event.is_some_and(|event| !dialog.asked.contains(&event));
    if tells {
        return question(harness, &Value::Object(members));
    }
    if other {
        return None;
    }
    Some(PaneViewAskParams {
        harness: harness.to_owned(),
        event: PaneViewAskEvent::Asked,
        tool: None,
        summary: None,
        truncated: Some(true),
        turn_ended: None,
        prompt_sent: None,
    })
}

/// The members of the object `payload` starts with that came whole, up to where it is cut or
/// stops being JSON. Only its own members: what a call holds cannot name the event.
fn leading(payload: &[u8]) -> Map<String, Value> {
    let mut members = Map::new();
    let Some(mut rest) = payload.trim_ascii_start().strip_prefix(b"{") else {
        return members;
    };
    while let Some((name, after)) = first::<String>(rest) {
        let Some(after) = after.trim_ascii_start().strip_prefix(b":") else {
            break;
        };
        let Some((value, after)) = first::<Value>(after) else {
            break;
        };
        // A number cut in two reads as a number: a member counts once something follows it.
        let after = after.trim_ascii_start();
        if !(after.starts_with(b",") || after.starts_with(b"}")) {
            break;
        }
        members.insert(name, value);
        let Some(next) = after.strip_prefix(b",") else {
            break;
        };
        rest = next;
    }
    members
}

/// The JSON value `text` starts with, and what follows it.
fn first<T: DeserializeOwned>(text: &[u8]) -> Option<(T, &[u8])> {
    let mut values = serde_json::Deserializer::from_slice(text).into_iter::<T>();
    let Some(Ok(value)) = values.next() else {
        return None;
    };
    Some((value, &text[values.byte_offset()..]))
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
    } else if dialog.ran.contains(&name) || dialog.ended.contains(&name) {
        PaneViewAskEvent::Settled
    } else if dialog.working.contains(&name) {
        PaneViewAskEvent::Working
    } else {
        return None;
    };
    // A start says only that the harness is at work: it names no question.
    let named = event != PaneViewAskEvent::Working;
    let notice = dialog
        .notice
        .as_ref()
        .filter(|_| event == PaneViewAskEvent::Asked);
    let (tool, input, keys) = match notice {
        Some(notice) => {
            if payload["notification_type"] != notice.permission {
                return None;
            }
            let details = &payload["details"];
            let tool = details["type"].as_str().map(|kind| {
                notice
                    .tools
                    .iter()
                    .find(|(named, _)| *named == kind)
                    .map_or(kind, |(_, tool)| tool)
            });
            (tool, details, notice.summary)
        }
        None => (
            payload["tool_name"].as_str(),
            &payload["tool_input"],
            SUMMARY_FIELDS,
        ),
    };
    let summary = keys
        .iter()
        .find_map(|key| input[*key].as_str())
        .filter(|_| named);
    Some(PaneViewAskParams {
        harness: harness.to_owned(),
        event,
        tool: tool
            .filter(|_| named)
            .map(|name| name.chars().take(TOOL_CHARS).collect()),
        summary: summary.map(|text| text.chars().take(SUMMARY_CHARS).collect()),
        // A summary the command cut is one the person is not shown whole.
        truncated: summary
            .is_some_and(|text| text.chars().count() > SUMMARY_CHARS)
            .then_some(true),
        turn_ended: TURN_ENDS.contains(&name).then_some(true),
        prompt_sent: (name == PROMPT_SENT).then_some(true),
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
        // This run of the hook: a bind tried again carries the same one.
        attempt_id: Some(uuid::Uuid::new_v4().simple().to_string()),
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
            for event in ["PostToolUse", "Stop", "StopFailure", "UserPromptSubmit"] {
                let payload = json!({"session_id":"s1","hook_event_name":event});
                let settled = question(harness, &payload).unwrap();
                assert_eq!(settled.event, PaneViewAskEvent::Settled, "{event}");
                assert!(settled.tool.is_none() && settled.summary.is_none());
                // Only the end of a turn says the harness is back at its prompt.
                assert_eq!(
                    settled.turn_ended,
                    TURN_ENDS.contains(&event).then_some(true)
                );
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
        for harness in [
            "registry.gemini",
            "registry.cursor",
            "registry.antigravity-acp",
            "registry.unknown",
        ] {
            assert!(question(harness, &asked).is_none(), "{harness}");
        }
        assert!(question("registry.claude-acp", &json!({"session_id":"s1"})).is_none());
    }

    /// The payloads Gemini CLI 0.46.0 sent its hooks (ADR 0194), with the values replaced.
    #[test]
    fn gemini_asks_by_its_notification_and_settles_after_the_tool_and_the_turn() {
        let notice = |details: Value| {
            json!({"session_id":"g1","hook_event_name":"Notification",
                "notification_type":"ToolPermission","message":"m","details":details})
        };
        let command = notice(json!({"type":"exec","title":"Confirm Shell Command",
            "command":"touch ./probe-file","rootCommand":"touch"}));
        let asked = question("registry.gemini", &command).unwrap();
        assert_eq!(asked.event, PaneViewAskEvent::Asked);
        assert_eq!(asked.tool.as_deref(), Some("run_shell_command"));
        assert_eq!(asked.summary.as_deref(), Some("touch ./probe-file"));
        // A dialog of another kind is told by its kind, which has no answers.
        let edit = notice(json!({"type":"edit","title":"Confirm Write: w.txt",
            "fileName":"w.txt","filePath":"/w/w.txt","newContent":"hello"}));
        let asked = question("registry.gemini", &edit).unwrap();
        assert_eq!(asked.tool.as_deref(), Some("edit"));
        assert_eq!(asked.summary.as_deref(), Some("/w/w.txt"));
        // The event after the tool ran names the tool and line of the question it ends.
        let ran = json!({"hook_event_name":"AfterTool","tool_name":"run_shell_command",
            "tool_input":{"command":"touch ./probe-file"}});
        let settled = question("registry.gemini", &ran).unwrap();
        assert_eq!(settled.event, PaneViewAskEvent::Settled);
        assert_eq!(settled.tool.as_deref(), Some("run_shell_command"));
        assert_eq!(settled.summary.as_deref(), Some("touch ./probe-file"));
        let done = json!({"hook_event_name":"AfterAgent","prompt":"p","prompt_response":"r"});
        let settled = question("registry.gemini", &done).unwrap();
        assert_eq!(settled.event, PaneViewAskEvent::Settled);
        assert!(settled.tool.is_none() && settled.summary.is_none());
        // Another notification is not a dialog.
        let other = json!({"hook_event_name":"Notification","notification_type":"other"});
        assert!(question("registry.gemini", &other).is_none());
        assert!(question("registry.claude-acp", &command).is_none());
    }

    #[test]
    fn a_payload_that_cannot_be_read_whole_is_a_question_that_cannot_be_shown() {
        let over = json!({"session_id":"g1","hook_event_name":"Notification",
            "notification_type":"ToolPermission","details":{"type":"edit",
            "newContent":"x".repeat(MAX_PAYLOAD_BYTES as usize)}})
        .to_string();
        assert!(parse(over.as_bytes()).is_err());
        // The command reads one byte past the bound, so what it holds is cut JSON.
        let cut = &over.as_bytes()[..MAX_PAYLOAD_BYTES as usize + 1];
        for payload in [cut, b"not json", b""] {
            let asked = unread("registry.gemini", payload).unwrap();
            assert_eq!(asked.event, PaneViewAskEvent::Asked);
            assert_eq!(asked.truncated, Some(true));
            assert!(asked.tool.is_none() && asked.summary.is_none());
        }
        // A tool that ran says nothing while its call is not whole, an event that asks nothing says
        // nothing, and a harness with no dialog never asks.
        for nothing in [
            &br#"{"hook_event_name":"AfterTool","tool_response":""#[..],
            br#"{"hook_event_name":"AfterTool","tool_name":"write_file","tool_input":{"content":""#,
            br#"{"hook_event_name":"AfterTool","tool_input":{},"tool_response":""#,
            br#"{"hook_event_name":"SessionStart","source":""#,
        ] {
            assert!(unread("registry.gemini", nothing).is_none());
        }
        assert!(unread("registry.cursor", cut).is_none());
        // The name of the event is the payload's own, not one inside what the call holds.
        let inside = br#"{"details":{"hook_event_name":"AfterAgent"},"hook_event_name":"Notific"#;
        assert_eq!(
            unread("registry.gemini", inside).unwrap().event,
            PaneViewAskEvent::Asked
        );
    }

    #[test]
    fn what_came_whole_of_a_long_payload_still_ends_its_question() {
        // The result of the tool is past the bound; what was called comes before it.
        let ran = br#"{"session_id":"s","hook_event_name":"PostToolUse","tool_name":"Bash",
            "tool_input":{"command":"touch ./probe-a"},"duration_ms": 12,"tool_response":{"out":"xx"#;
        for harness in ["registry.claude-acp", "registry.codex-acp"] {
            let settled = unread(harness, ran).unwrap();
            assert_eq!(settled.event, PaneViewAskEvent::Settled);
            assert_eq!(settled.tool.as_deref(), Some("Bash"));
            assert_eq!(settled.summary.as_deref(), Some("touch ./probe-a"));
        }
        for (harness, event) in [
            ("registry.claude-acp", "Stop"),
            ("registry.codex-acp", "UserPromptSubmit"),
            ("registry.gemini", "AfterAgent"),
            ("registry.gemini", "BeforeAgent"),
        ] {
            let turn = format!(r#"{{"hook_event_name":"{event}","prompt":"xx"#);
            let settled = unread(harness, turn.as_bytes()).unwrap();
            assert_eq!(settled.event, PaneViewAskEvent::Settled, "{event}");
            assert!(settled.tool.is_none() && settled.summary.is_none());
        }
        // The start of a tool with a long input, a file to write for one.
        let starts =
            br#"{"hook_event_name":"PreToolUse","tool_name":"Write","tool_input":{"content":"xx"#;
        let working = unread("registry.claude-acp", starts).unwrap();
        assert_eq!(working.event, PaneViewAskEvent::Working);
        assert_eq!(leading(b"{\"a\":1,\"b\":23").len(), 1);
    }

    #[test]
    fn a_payload_without_a_session_says_nothing() {
        assert!(told("h", &json!({"hook_event_name": "Stop"})).is_none());
        assert!(told("h", &json!({"session_id": ""})).is_none());
        assert!(told("h", &json!({"session_id": 7})).is_none());
    }
}
