//! OpenCode: the conversation lives in the harness's server and its database, never in a line
//! file. `opencode api GET /api/session/<id>/message?limit=N` prints a page `{"data": [...]}` of
//! the newest messages, the newest first. A message is `{id, type, time, ...}`:
//!
//! - `user`: `text` (and `files`);
//! - `assistant`: `content`, a list of `reasoning`, `text` and `tool` blocks. A tool block has an
//!   `id`, a `name` and a `state` whose `status` goes `streaming`, `running`, then `completed` or
//!   `error` (a call the person refused is an `error` of type `permission.rejected`);
//! - `idle`: the harness stopped, with an `outcome` of `succeeded`, `failed` or `interrupted`;
//! - bookkeeping: `system`, `synthetic`, `compaction` and the switches of agent, model and location.
//!
//! Not drawn yet: the `skill` and `shell` messages (the output of a shell the person ran) are
//! counted as unknown; `shell` is content for a later slice.
//!
//! A question about a tool is not a message of the listing: it is an event of the server, which a
//! later source reads (contract 28, section 3).

use super::{Prompt, Served, ShownBox, ShownPrompt};
use crate::draft::{Decoder, Draft};
use serde_json::Value;
use soyeht_protocol::TurnStopReason;

pub(super) const SERVED: Served = Served {
    id: "registry.opencode",
    slug: "opencode",
    args: request,
    decoder: || Box::new(OpenCode),
    prompt: Prompt {
        bracketed_paste: true,
        ready_starts: &[],
        seen_in: "2.2.5",
        shown: Some(&ShownPrompt {
            mark: '❯',
            ruled: false,
            empty: "❯",
            grey: false,
            footer: crate::shown::FOOTER_ROWS,
            dialog: &["enter confirm"],
            working: &["esc interrupt"],
            spinner: &[],
            status: &[],
            boxed: Some(ShownBox {
                edge: '┃',
                close: ('╹', '▀'),
                names: " · ",
                placeholder: "Ask anything…",
            }),
        }),
    },
};

/// Kinds of message the view has nothing to draw for.
const BOOKKEEPING: &[&str] = &[
    "system",
    "synthetic",
    "compaction",
    "agent-switched",
    "model-switched",
    "location-switched",
];

/// Fields of a tool's input that say what it does, the first one present first.
const SUMMARY_FIELDS: &[&str] = &["command", "pattern", "filePath", "path", "description"];

/// The program's arguments that print the newest `limit` messages of `session`, the newest first.
fn request(session: &str, limit: usize) -> Vec<String> {
    vec![
        "api".to_owned(),
        "GET".to_owned(),
        format!("/api/session/{session}/message?limit={limit}&order=desc"),
    ]
}

struct OpenCode;

impl Decoder for OpenCode {
    fn record(&mut self, _offset: u64, record: &Value, out: &mut Vec<Draft>) -> bool {
        let Some(id) = record["id"].as_str() else {
            return false;
        };
        match record["type"].as_str().unwrap_or("") {
            "user" => {
                let text = record["text"].as_str().unwrap_or("");
                if !text.trim().is_empty() {
                    out.push(Draft::User {
                        id: id.to_owned(),
                        at: None,
                        text: text.to_owned(),
                    });
                }
            }
            "assistant" => return assistant(id, record, out),
            "idle" => out.push(Draft::TurnEnd {
                id: id.to_owned(),
                at: None,
                reason: match record["outcome"].as_str() {
                    Some("interrupted") => TurnStopReason::Cancelled,
                    Some("failed") => TurnStopReason::Error,
                    _ => TurnStopReason::EndTurn,
                },
            }),
            other => return BOOKKEEPING.contains(&other),
        }
        true
    }
}

/// The blocks of one reply. A text block is an item of its own, named by the reply and its place,
/// so the reply read again gives the same ids.
fn assistant(id: &str, record: &Value, out: &mut Vec<Draft>) -> bool {
    let Some(blocks) = record["content"].as_array() else {
        return false;
    };
    let mut used = true;
    for (place, block) in blocks.iter().enumerate() {
        match block["type"].as_str().unwrap_or("") {
            "text" => out.push(Draft::Assistant {
                id: format!("{id}#{place}"),
                at: None,
                text: block["text"].as_str().unwrap_or("").to_owned(),
            }),
            "tool" => tool(block, out),
            // Its thinking is not shown; any other block is one this decoder was not taught.
            "reasoning" => {}
            _ => used = false,
        }
    }
    used
}

fn tool(block: &Value, out: &mut Vec<Draft>) {
    let Some(call) = block["id"].as_str() else {
        return;
    };
    let name = block["name"].as_str().unwrap_or("tool");
    let state = &block["state"];
    out.push(Draft::Tool {
        id: call.to_owned(),
        at: None,
        name: name.to_owned(),
        summary: summary(name, &state["input"]),
    });
    // `streaming` and `running` are a call that has not ended; a status not known is the same.
    match state["status"].as_str() {
        Some("completed") => out.push(Draft::ToolResult {
            call_id: call.to_owned(),
            failed: false,
        }),
        Some("error") => out.push(Draft::ToolResult {
            call_id: call.to_owned(),
            failed: true,
        }),
        _ => {}
    }
}

/// The one line a call is shown as: its name and what it works on.
fn summary(name: &str, input: &Value) -> String {
    SUMMARY_FIELDS
        .iter()
        .find_map(|field| input[field].as_str())
        .map_or_else(|| name.to_owned(), |detail| format!("{name} {detail}"))
}
