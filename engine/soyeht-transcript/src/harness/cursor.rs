//! Cursor's agent: in the `projects` folder of its `.cursor` home folder, `<folder of the working
//! directory>/agent-transcripts/<chat id>/<chat id>.jsonl`, one JSON object per line, appended while
//! it runs.
//!
//! A line is `{"role", "message": {"content": [...]}}`, a `user` or `assistant` message whose blocks
//! are `text` or `tool_use`, or `{"type": "turn_ended", "status"}` when the turn finishes. The
//! record carries no ids and no tool results, so an item is named by its line's offset, and the
//! calls of a turn are settled when the turn ends. A question about a tool is not in the record, and
//! no hook says one is shown, so none is shown here (ADR 0194, "How each harness tells its
//! question").

use serde_json::Value;
use soyeht_protocol::{TurnStopReason, limits::RENDERED_VIEW_WINDOW_ITEMS};
use std::{
    collections::VecDeque,
    io,
    path::{Path, PathBuf},
};

use crate::draft::{Decoder, Draft};
use crate::locate;

use super::{Dialog, Harness, Prompt};

pub(super) const HARNESS: Harness = Harness {
    id: "registry.cursor",
    slug: "cursor",
    locate: find_chat,
    decoder: || Box::new(Chat::default()),
    dialog: Dialog::UNSEEN,
    prompt: Prompt::UNSEEN,
};

/// The tag that holds what the person typed; the harness puts its own notes (the time, the skills
/// attached) around it.
const QUERY: (&str, &str) = ("<user_query>", "</user_query>");

/// What the harness puts at the start of a `user` message that the person did not write.
const INJECTED: &str = "<manually_attached_skills";

/// The status of a turn that ran to its end.
const SUCCESS: &str = "success";

fn find_chat(home: &Path, session: &str) -> io::Result<Option<PathBuf>> {
    let name = format!("{session}.jsonl");
    // The folder of the working directory, `agent-transcripts`, and the folder of the chat.
    locate::find(&home.join(".cursor").join("projects"), session, 3, |file| {
        file == name
    })
}

/// The calls of the turn that has not ended: the record never says one finished.
#[derive(Default)]
struct Chat {
    open: VecDeque<String>,
}

impl Decoder for Chat {
    fn record(&mut self, offset: u64, record: &Value, out: &mut Vec<Draft>) -> bool {
        if record["type"].as_str() == Some("turn_ended") {
            self.end(offset, record["status"].as_str(), out);
            return true;
        }
        let role = record["role"].as_str().unwrap_or("");
        let content = &record["message"]["content"];
        match (role, content) {
            ("user" | "assistant", Value::Array(blocks)) => {
                for (index, block) in blocks.iter().enumerate() {
                    self.block(offset, index, role, block, out);
                }
                true
            }
            _ => false,
        }
    }
}

impl Chat {
    fn block(
        &mut self,
        offset: u64,
        index: usize,
        role: &str,
        block: &Value,
        out: &mut Vec<Draft>,
    ) {
        let id = format!("o{offset}#{index}");
        match (role, block["type"].as_str()) {
            ("user", Some("text")) => {
                if let Some(text) = typed(block["text"].as_str().unwrap_or("")) {
                    self.settle(true, out);
                    out.push(Draft::User { id, at: None, text });
                }
            }
            ("assistant", Some("text")) => {
                let text = block["text"].as_str().unwrap_or("").trim();
                if !text.is_empty() {
                    out.push(Draft::Assistant {
                        id,
                        at: None,
                        text: text.to_owned(),
                    });
                }
            }
            ("assistant", Some("tool_use")) => {
                let name = block["name"].as_str().unwrap_or("tool");
                self.open.push_back(id.clone());
                while self.open.len() > RENDERED_VIEW_WINDOW_ITEMS {
                    self.open.pop_front();
                }
                out.push(Draft::Tool {
                    id,
                    at: None,
                    name: name.to_owned(),
                    summary: summary(name, &block["input"]),
                });
            }
            // A block of another kind has nothing to draw.
            _ => {}
        }
    }

    /// The turn is over: its calls ended with it, as the status says, and so did the turn.
    fn end(&mut self, offset: u64, status: Option<&str>, out: &mut Vec<Draft>) {
        let done = status == Some(SUCCESS);
        self.settle(!done, out);
        out.push(Draft::TurnEnd {
            id: format!("o{offset}"),
            at: None,
            reason: if done {
                TurnStopReason::EndTurn
            } else {
                TurnStopReason::Cancelled
            },
        });
    }

    fn settle(&mut self, failed: bool, out: &mut Vec<Draft>) {
        for call_id in self.open.drain(..) {
            out.push(Draft::ToolResult { call_id, failed });
        }
    }
}

/// What the person typed in a `user` text block, or none for a note the harness added alone.
fn typed(text: &str) -> Option<String> {
    let typed = match text.split_once(QUERY.0) {
        Some((_, rest)) => rest.split_once(QUERY.1).map_or(rest, |(query, _)| query),
        None if text.trim_start().starts_with(INJECTED) => return None,
        None => text,
    };
    let typed = typed.trim();
    (!typed.is_empty()).then(|| typed.to_owned())
}

/// The arguments of a call that say what it does, the first one it has.
const SUMMARY_KEYS: [&str; 7] = [
    "command",
    "path",
    "glob_pattern",
    "pattern",
    "query",
    "url",
    "description",
];

/// The one line a call is shown as: its name and the first of those arguments it has.
fn summary(name: &str, input: &Value) -> String {
    let said = SUMMARY_KEYS.iter().find_map(|key| input[*key].as_str());
    said.map_or_else(|| name.to_owned(), |said| format!("{name} {said}"))
}
