//! Claude Code: `~/.claude/projects/<folder of the working directory>/<session id>.jsonl`, one JSON
//! object per line, appended while it runs (the file is the session id plus `.jsonl`).
//!
//! A line is `user` (the person's text, or the results of tool calls), `assistant` (one block of a
//! reply: text, thinking or a tool call; the last block of a reply carries its `stop_reason`) or
//! bookkeeping the view does not draw.

use super::{Answer, Dialog, Harness, Prompt, ShownPrompt};
use crate::{
    draft::{Decoder, Draft},
    locate,
};
use serde_json::Value;
use soyeht_protocol::{PermissionOptionKind, TurnStopReason};
use std::{
    io,
    path::{Path, PathBuf},
};

pub(super) const HARNESS: Harness = Harness {
    id: "registry.claude-acp",
    slug: "claude",
    locate: find,
    decoder: || Box::new(Claude),
    dialog: Dialog {
        told_by_every_release: true,
        // Seen in the program's own dialog (ADR 0194): `1` is "Yes" and Esc declines, in the
        // dialog of a command. The dialog of a file written has the same keys, but its hook says
        // only the path and never what is written, so the phone could not show what it allows:
        // that question is shown with no answers. The others (an edit, a fetch, a tool of a
        // server, a plan, a question put to the person) list other options.
        // The requests of two subagents are told together while the first one's dialog is on
        // the screen, so the dialog is told from the screen.
        tools: &["Bash"],
        answers: &[
            Answer {
                keys: "1",
                label: "Yes",
                kind: PermissionOptionKind::AllowOnce,
            },
            Answer {
                keys: "\u{1b}",
                label: "No",
                kind: PermissionOptionKind::RejectOnce,
            },
        ],
        shown: Some(&crate::shown::ShownDialog::Ruled {
            title: "Bash command",
            question: "Do you want to proceed?",
            allow: "1. Yes",
            footer: ("tab to amend", "esc to cancel"),
        }),
        at_once: false,
    },
    // The start hook ran once the prompt was up, after the trust, key, project server and
    // permission-mode screens (ADR 0194). `resume` and `compact` were not seen.
    prompt: Prompt {
        bracketed_paste: true,
        ready_starts: &["startup", "clear"],
        seen_in: "2.1.354",
        shown: Some(&ShownPrompt {
            mark: '❯',
            ruled: true,
            empty: "❯",
            grey: false,
            footer: crate::shown::FOOTER_ROWS,
            dialog: &[
                "esc to cancel",
                "esc to go back",
                "esc to exit",
                "enter to confirm",
                "enter to select",
            ],
            // A narrow screen cuts the footer's words.
            working: &["esc to interr"],
            spinner: &['·', '✢', '✳', '✶', '✻', '✽', '*', '∗'],
            // Its words stand in the footer.
            status: &[],
            boxed: None,
        }),
    },
};

/// The kinds of line that are the harness's own bookkeeping, which the view has nothing to draw
/// for. A kind not here and not drawn is counted as one the decoder does not know.
const BOOKKEEPING: &[&str] = &[
    "system",
    "attachment",
    "queue-operation",
    "ai-title",
    "custom-title",
    "agent-name",
    "last-prompt",
    "permission-mode",
    "mode",
    "file-history-snapshot",
    "summary",
    "progress",
    "cost-state",
    "atis-latch",
    "api-request",
    "api-request-shape",
    "api-request-blob",
    "data-flow-records",
    "pr-link",
    "bridge-session",
    "api-request-route",
    "session-owner",
    "artifact-autoreact-ledger",
    "file-history-delta",
];

/// What the harness writes for a request the person interrupted.
const INTERRUPTED: &str = "[Request interrupted by user";

fn find(home: &Path, session: &str) -> io::Result<Option<PathBuf>> {
    // One folder per working directory, and the record in it under the exact name.
    locate::find_exact(
        &home.join(".claude").join("projects"),
        session,
        1,
        &format!("{session}.jsonl"),
    )
}

struct Claude;

impl Decoder for Claude {
    fn record(&mut self, _offset: u64, record: &Value, out: &mut Vec<Draft>) -> bool {
        let kind = record["type"].as_str().unwrap_or("");
        match kind {
            "user" | "assistant" => {
                // A subagent's own turns, the harness's own notes and the summary it writes in place
                // of a compacted conversation are not what the person or the model said.
                if [
                    record["isSidechain"].as_bool(),
                    record["isMeta"].as_bool(),
                    record["isCompactSummary"].as_bool(),
                ]
                .contains(&Some(true))
                {
                    return true;
                }
                let id = record["uuid"].as_str().unwrap_or("");
                if id.is_empty() {
                    return false;
                }
                let at = record["timestamp"].as_str().map(str::to_owned);
                if kind == "user" {
                    user(id, at, &record["message"]["content"], out)
                } else {
                    assistant(id, at, &record["message"], out)
                }
            }
            other => BOOKKEEPING.contains(&other),
        }
    }
}

fn user(id: &str, at: Option<String>, content: &Value, out: &mut Vec<Draft>) -> bool {
    match content {
        Value::String(text) => person(id, at, text, out),
        Value::Array(blocks) => {
            for (index, block) in blocks.iter().enumerate() {
                match block["type"].as_str() {
                    Some("text") => {
                        let text = block["text"].as_str().unwrap_or("");
                        person(&numbered(id, index), at.clone(), text, out);
                    }
                    Some("tool_result") => {
                        if let Some(call) = block["tool_use_id"].as_str() {
                            out.push(Draft::ToolResult {
                                call_id: call.to_owned(),
                                failed: block["is_error"].as_bool() == Some(true),
                            });
                        }
                    }
                    // An image the person attached has no text to draw.
                    _ => {}
                }
            }
        }
        _ => return false,
    }
    true
}

/// What the person typed, or the end of a turn they interrupted.
fn person(id: &str, at: Option<String>, text: &str, out: &mut Vec<Draft>) {
    if text.trim().is_empty() {
        return;
    }
    if text.starts_with(INTERRUPTED) {
        out.push(Draft::TurnEnd {
            id: format!("{id}#end"),
            at,
            reason: TurnStopReason::Cancelled,
        });
        return;
    }
    out.push(Draft::User {
        id: id.to_owned(),
        at,
        text: text.to_owned(),
    });
}

fn assistant(id: &str, at: Option<String>, message: &Value, out: &mut Vec<Draft>) -> bool {
    let Some(blocks) = message["content"].as_array() else {
        return false;
    };
    for (index, block) in blocks.iter().enumerate() {
        match block["type"].as_str() {
            Some("text") => out.push(Draft::Assistant {
                id: numbered(id, index),
                at: at.clone(),
                text: block["text"].as_str().unwrap_or("").to_owned(),
            }),
            Some("tool_use") => {
                if let Some(call) = block["id"].as_str() {
                    let name = block["name"].as_str().unwrap_or("tool");
                    out.push(Draft::Tool {
                        id: call.to_owned(),
                        at: at.clone(),
                        name: name.to_owned(),
                        summary: summary(name, &block["input"]),
                    });
                }
            }
            // Thinking is not drawn.
            _ => {}
        }
    }
    if let Some(reason) = message["stop_reason"].as_str().and_then(stop_reason) {
        out.push(Draft::TurnEnd {
            id: format!("{id}#end"),
            at,
            reason,
        });
    }
    true
}

/// The block's place in its line, so two text blocks of one line are two items.
fn numbered(id: &str, index: usize) -> String {
    if index == 0 {
        id.to_owned()
    } else {
        format!("{id}#{index}")
    }
}

/// The end of a turn a `stop_reason` says. `tool_use` is not an end: the harness runs the tool and
/// goes on.
fn stop_reason(reason: &str) -> Option<TurnStopReason> {
    match reason {
        "end_turn" | "stop_sequence" => Some(TurnStopReason::EndTurn),
        "max_tokens" => Some(TurnStopReason::MaxTokens),
        "refusal" => Some(TurnStopReason::Refusal),
        _ => None,
    }
}

/// The one line a tool call is shown as: its name and the argument that says what it does.
fn summary(name: &str, input: &Value) -> String {
    let argument = [
        "command",
        "file_path",
        "path",
        "pattern",
        "url",
        "query",
        "description",
        "prompt",
    ]
    .iter()
    .find_map(|key| input[*key].as_str());
    match argument {
        Some(argument) => format!("{name} {argument}"),
        None => name.to_owned(),
    }
}
