//! Codex: `~/.codex/sessions/<year>/<month>/<day>/rollout-<time>-<thread id>.jsonl`, one JSON
//! object per line, `{"type", "payload"}`, appended while it runs.
//!
//! The conversation is the `response_item` lines (`message`, the calls and their outputs); a
//! finished turn is the `event_msg` `task_complete`. A question about a tool is not in the record:
//! it exists only in the harness's app server and its hook (contract 28, section 3).

use serde_json::Value;
use soyeht_protocol::{PermissionOptionKind, TurnStopReason};
use std::{
    io,
    path::{Path, PathBuf},
};

use super::{Answer, Dialog, Harness, Prompt, ShownPrompt};
use crate::{
    draft::{Decoder, Draft},
    locate,
};

pub(super) const HARNESS: Harness = Harness {
    id: "registry.codex-acp",
    slug: "codex",
    locate: find,
    decoder: || Box::new(Codex),
    dialog: Dialog {
        told_by_every_release: true,
        // Seen in the program's own dialog (ADR 0194): `y` proceeds and Esc declines, in the
        // dialog of a command. Its hotkeys need no Enter. A patch, a tool of a server and a
        // permission request are other dialogs. Two calls of one reply are told together while
        // the first one's dialog is on the screen, so the dialog is told from the screen.
        tools: &["Bash"],
        answers: &[
            Answer {
                keys: "y",
                label: "Yes, proceed",
                kind: PermissionOptionKind::AllowOnce,
            },
            Answer {
                keys: "\u{1b}",
                label: "No, and tell it what to do differently",
                kind: PermissionOptionKind::RejectOnce,
            },
        ],
        shown: Some(&crate::shown::ShownDialog::Listed {
            title: "Would you like to run the following command?",
            above: &["Environment: ", "Reason: "],
            mark: "$ ",
            allow: "1. Yes, proceed (y)",
            footer: "Press enter to confirm or esc to cancel",
        }),
        at_once: false,
    },
    // The prompt turns bracketed paste on. When its start hook runs, against the screens before
    // the prompt, was not seen, so no start counts.
    prompt: Prompt {
        bracketed_paste: true,
        ready_starts: &[],
        seen_in: "0.179.0",
        shown: Some(&ShownPrompt {
            mark: '›',
            // 0.169.0 draws none, 0.179.0 does.
            ruled: false,
            empty: "› Ask Codex to do anything",
            grey: false,
            footer: crate::shown::FOOTER_ROWS,
            dialog: &[
                "esc to cancel",
                "esc to go back",
                "esc back",
                "enter to confirm",
                "enter confirm",
                "enter select",
                "enter continue",
                "press enter to",
            ],
            working: &["esc to interrupt"],
            spinner: &[],
            status: &['•', '◦'],
            boxed: None,
        }),
    },
};

/// Lines of the top level the view has nothing to draw for.
const BOOKKEEPING: &[&str] = &[
    "session_meta",
    "turn_context",
    "token_usage_record",
    "world_state",
    "compacted",
];

/// `event_msg` kinds the view has nothing to draw for: the turn's own bookkeeping, and events that
/// repeat what a `response_item` says.
const EVENTS: &[&str] = &[
    "task_started",
    "token_count",
    "item_completed",
    "thread_settings_applied",
    "user_message",
    "agent_message",
    "agent_reasoning",
    "exec_command_begin",
    "exec_command_end",
    "patch_apply_begin",
    "patch_apply_end",
    "mcp_tool_call_begin",
    "mcp_tool_call_end",
    "context_compacted",
];

/// `response_item` kinds with nothing to draw.
const ITEMS: &[&str] = &["reasoning", "additional_tools", "web_search_call"];

/// What the harness puts at the start of a `user` message that the person did not write.
const INJECTED: &[&str] = &[
    "<environment_context",
    "<user_instructions",
    "<permissions",
    "<turn_aborted",
    "# AGENTS.md instructions",
];

fn find(home: &Path, session: &str) -> io::Result<Option<PathBuf>> {
    let suffix = format!("-{session}.jsonl");
    // Year, month and day folders.
    locate::find(&home.join(".codex").join("sessions"), session, 3, |file| {
        file.starts_with("rollout-") && file.ends_with(&suffix)
    })
}

struct Codex;

impl Decoder for Codex {
    fn record(&mut self, offset: u64, record: &Value, out: &mut Vec<Draft>) -> bool {
        let at = record["timestamp"].as_str().map(str::to_owned);
        let payload = &record["payload"];
        let kind = payload["type"].as_str().unwrap_or("");
        match record["type"].as_str().unwrap_or("") {
            "response_item" => item(offset, at, kind, payload, out),
            "event_msg" => event(offset, at, kind, payload, out),
            other => BOOKKEEPING.contains(&other),
        }
    }
}

fn item(
    offset: u64,
    at: Option<String>,
    kind: &str,
    payload: &Value,
    out: &mut Vec<Draft>,
) -> bool {
    match kind {
        "message" => return message(offset, at, payload, out),
        "function_call" | "custom_tool_call" | "local_shell_call" => {
            let Some(call) = payload["call_id"].as_str() else {
                return false;
            };
            let name = payload["name"].as_str().unwrap_or("shell");
            out.push(Draft::Tool {
                id: call.to_owned(),
                at,
                name: name.to_owned(),
                summary: summary(name, payload),
            });
        }
        "function_call_output" | "custom_tool_call_output" | "local_shell_call_output" => {
            let Some(call) = payload["call_id"].as_str() else {
                return false;
            };
            out.push(Draft::ToolResult {
                call_id: call.to_owned(),
                failed: exit_failed(&payload["output"]),
            });
        }
        other => return ITEMS.contains(&other),
    }
    true
}

fn message(offset: u64, at: Option<String>, payload: &Value, out: &mut Vec<Draft>) -> bool {
    let role = payload["role"].as_str().unwrap_or("");
    let id = payload["id"]
        .as_str()
        .map_or_else(|| format!("o{offset}"), str::to_owned);
    let Some(parts) = payload["content"].as_array() else {
        return false;
    };
    let text: String = parts
        .iter()
        .filter_map(|part| part["text"].as_str())
        .collect::<Vec<_>>()
        .join("\n");
    match role {
        "user"
            if !text.trim().is_empty()
                && !INJECTED
                    .iter()
                    .any(|mark| text.trim_start().starts_with(mark)) =>
        {
            out.push(Draft::User { id, at, text });
        }
        "assistant" => out.push(Draft::Assistant { id, at, text }),
        // The instructions the harness gives itself, and the notes it adds, are not the conversation.
        _ => {}
    }
    true
}

fn event(
    offset: u64,
    at: Option<String>,
    kind: &str,
    payload: &Value,
    out: &mut Vec<Draft>,
) -> bool {
    let turn = payload["turn_id"]
        .as_str()
        .map_or_else(|| format!("o{offset}"), str::to_owned);
    match kind {
        "task_complete" => out.push(Draft::TurnEnd {
            id: format!("{turn}#end"),
            at,
            reason: TurnStopReason::EndTurn,
        }),
        "turn_aborted" => out.push(Draft::TurnEnd {
            id: format!("{turn}#end"),
            at,
            reason: TurnStopReason::Cancelled,
        }),
        other => return EVENTS.contains(&other),
    }
    true
}

/// The one line a call is shown as: the command a shell call runs, or the call's name.
fn summary(name: &str, payload: &Value) -> String {
    let arguments = parsed(&payload["arguments"]);
    let command = arguments
        .as_ref()
        .map(|arguments| &arguments["command"])
        .or(Some(&payload["action"]["command"]))
        .and_then(|command| match command {
            Value::String(text) => Some(text.clone()),
            Value::Array(parts) => Some(
                parts
                    .iter()
                    .filter_map(Value::as_str)
                    .collect::<Vec<_>>()
                    .join(" "),
            ),
            _ => None,
        })
        .filter(|command| !command.is_empty());
    match command {
        Some(command) => format!("{name} {command}"),
        None => name.to_owned(),
    }
}

/// Whether a call's output says it ended with a failure: a shell's output is JSON text that carries
/// the exit code.
fn exit_failed(output: &Value) -> bool {
    parsed(output)
        .and_then(|output| output["metadata"]["exit_code"].as_i64())
        .is_some_and(|code| code != 0)
}

/// The JSON a string field holds, when it holds JSON: the harness puts a call's arguments and a
/// shell's result there as text, and a plain text is not an error, it is just not JSON.
fn parsed(field: &Value) -> Option<Value> {
    serde_json::from_str::<Value>(field.as_str()?).ok()
}
