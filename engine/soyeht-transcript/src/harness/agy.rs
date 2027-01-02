//! The Antigravity CLI (`agy`): `~/.gemini/<product>/brain/<conversation id>/.system_generated/logs/
//! transcript.jsonl`, one JSON object per step, written as the steps happen. `<product>` is
//! `antigravity` or, for the older command line, `antigravity-cli`; the conversation id is the
//! name of the folder.
//!
//! A step is `{step_index, source, type, status, created_at, ...}`. The person's text is a
//! `USER_INPUT` step. The model's turn is `PLANNER_RESPONSE` steps: one that carries `tool_calls`
//! (calls have no id of their own) or one that carries the reply's `content` and so ends the turn.
//! Each call is answered, in order, by the next step of the model that is not a planner step
//! (whatever its type), with an `exit_code` for a command. The record carries no question about a
//! call, and no hook says one is shown, so none is shown here (ADR 0194, "How each harness tells
//! its question").

use super::{Dialog, Harness, Prompt, ShownPrompt};
use crate::{
    draft::{Decoder, Draft},
    locate::in_session_folder,
};
use serde_json::Value;
use soyeht_protocol::TurnStopReason;
use std::{
    collections::VecDeque,
    io,
    path::{Path, PathBuf},
};

pub(super) const HARNESS: Harness = Harness {
    id: "registry.antigravity-acp",
    slug: "agy",
    locate: find,
    decoder: || Box::<Agy>::default(),
    dialog: Dialog::UNSEEN,
    prompt: Prompt {
        bracketed_paste: true,
        ready_starts: &[],
        seen_in: "1.6.4",
        shown: Some(&ShownPrompt {
            mark: '>',
            ruled: true,
            empty: ">",
            grey: true,
            footer: 6,
            // The lists over the line, its dialogs and its questions all say it.
            dialog: &["↑/↓ navigate"],
            working: &["esc to cancel"],
            spinner: &[],
            // Its words stand in the footer.
            status: &[],
            boxed: None,
        }),
    },
};

/// The folders of `~/.gemini` that hold the conversations of the command line, newest product
/// first.
const PRODUCTS: &[&str] = &["antigravity", "antigravity-cli"];

/// Steps the harness writes for itself: its notes to the model, and the summary it keeps in place
/// of a long conversation. The view has nothing to draw for them.
const NOTES: &[&str] = &["SYSTEM_MESSAGE", "CHECKPOINT", "CONVERSATION_HISTORY"];

/// The statuses of a step that say its call did not succeed.
const FAILED: &[&str] = &["ERROR", "CANCELED", "HALTED", "INTERRUPTED"];

/// The statuses of a step that say its call has not ended: it runs in the background, or waits.
const OPEN: &[&str] = &["PENDING", "QUEUED", "RUNNING", "WAITING", "GENERATING"];

/// The arguments of a call, in the order the one line it is shown as is taken from.
const DETAIL: &[&str] = &[
    "CommandLine",
    "toolSummary",
    "AbsolutePath",
    "TargetFile",
    "Path",
    "DirectoryPath",
    "focus",
    "intention",
];

/// The most calls waiting for an answer, and answered steps remembered, so a record whose steps
/// never match cannot grow what is held.
const HELD: usize = 500;

fn find(home: &Path, session: &str) -> io::Result<Option<PathBuf>> {
    let record = Path::new(".system_generated")
        .join("logs")
        .join("transcript.jsonl");
    for product in PRODUCTS {
        let root = home.join(".gemini").join(product).join("brain");
        if let Some(found) = in_session_folder(&root, session, &record)? {
            return Ok(Some(found));
        }
    }
    Ok(None)
}

struct Answered {
    step: u64,
    call: String,
    open: bool,
}

#[derive(Default)]
struct Agy {
    /// The calls seen and not yet answered, oldest first.
    waiting: VecDeque<String>,
    /// The call each answering step stood for, oldest first, so a step written again is the same
    /// answer.
    answered: VecDeque<Answered>,
}

impl Decoder for Agy {
    fn record(&mut self, _offset: u64, record: &Value, out: &mut Vec<Draft>) -> bool {
        let Some(step) = record["step_index"].as_u64() else {
            return false;
        };
        let at = record["created_at"].as_str().map(str::to_owned);
        let kind = record["type"].as_str().unwrap_or("");
        match kind {
            "USER_INPUT" => {
                self.fail_waiting(out);
                out.push(Draft::User {
                    id: format!("s{step}"),
                    at,
                    text: record["content"].as_str().unwrap_or("").to_owned(),
                });
            }
            "PLANNER_RESPONSE" => self.planner(step, at, record, out),
            other if NOTES.contains(&other) => {}
            _ if record["source"].as_str() == Some("MODEL") => self.answer(step, record, out),
            _ => return false,
        }
        true
    }
}

impl Agy {
    fn planner(&mut self, step: u64, at: Option<String>, record: &Value, out: &mut Vec<Draft>) {
        for (index, call) in record["tool_calls"]
            .as_array()
            .into_iter()
            .flatten()
            .enumerate()
        {
            let id = format!("s{step}c{index}");
            let name = call["name"].as_str().unwrap_or("tool");
            out.push(Draft::Tool {
                id: id.clone(),
                at: at.clone(),
                name: name.to_owned(),
                summary: summary(name, &call["args"]),
            });
            // A call written again is not one more to answer.
            if !self.waiting.contains(&id) && !self.answered.iter().any(|held| held.call == id) {
                self.waiting.push_back(id);
            }
        }
        while self.waiting.len() > HELD {
            self.waiting.pop_front();
        }
        // A reply with no call is what the model says last: the turn is over.
        if let Some(text) = record["content"].as_str().filter(|text| !text.is_empty()) {
            out.push(Draft::Assistant {
                id: format!("s{step}"),
                at: at.clone(),
                text: text.to_owned(),
            });
            if record["tool_calls"].as_array().is_none_or(Vec::is_empty) {
                // A call the record never answered: its place is not for a call of the next turn.
                self.fail_waiting(out);
                out.push(Draft::TurnEnd {
                    id: format!("s{step}#end"),
                    at,
                    reason: TurnStopReason::EndTurn,
                });
            }
        }
    }

    /// The step that answers the oldest call not yet answered. A call that has not ended (it runs
    /// in the background) takes its answer's place and stays open.
    fn answer(&mut self, step: u64, record: &Value, out: &mut Vec<Draft>) {
        let status = record["status"].as_str().unwrap_or("DONE");
        let open = OPEN.contains(&status);
        let call = match self.answered.iter_mut().find(|held| held.step == step) {
            Some(held) => {
                held.open = open;
                held.call.clone()
            }
            None => {
                let Some(call) = self.waiting.pop_front() else {
                    return;
                };
                if self.answered.len() >= HELD {
                    match self.answered.iter().position(|held| !held.open) {
                        Some(index) => {
                            self.answered.remove(index);
                        }
                        None => {
                            self.answered.pop_front();
                        }
                    }
                }
                self.answered.push_back(Answered {
                    step,
                    call: call.clone(),
                    open,
                });
                call
            }
        };
        if open {
            return;
        }
        let failed =
            FAILED.contains(&status) || record["exit_code"].as_i64().is_some_and(|code| code != 0);
        out.push(Draft::ToolResult {
            call_id: call,
            failed,
        });
    }

    fn fail_waiting(&mut self, out: &mut Vec<Draft>) {
        for call_id in self.waiting.drain(..) {
            out.push(Draft::ToolResult {
                call_id,
                failed: true,
            });
        }
    }
}

/// The one line a call is shown as: its name and what it works on.
fn summary(name: &str, args: &Value) -> String {
    let detail = DETAIL
        .iter()
        .filter_map(|key| args[*key].as_str())
        .find(|detail| !detail.is_empty());
    match detail {
        Some(detail) => format!("{name} {detail}"),
        None => name.to_owned(),
    }
}
