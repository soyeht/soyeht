//! Gemini CLI: `~/.gemini/tmp/<project>/chats/session-<time>-<first 8 of the session id>.jsonl`,
//! appended while it runs. A line is one of three things:
//!
//! - a message (`{"id", "type", "content", ...}`): `user`, `gemini` (its `toolCalls` carry each
//!   call with the status it ended in, and `thoughts` and `tokens` are not drawn) or a note
//!   (`info`, `warning`, `error`). A message written again with the same id is an update of it,
//!   which is what the view's replace-by-id does;
//! - `{"$set": {...}}`, an update of the header. Its `messages` replaces the whole conversation
//!   (the harness writes it when it rebuilds its history), so each message of it is read like a
//!   message line;
//! - `{"$rewindTo": id}`, which drops the message `id` and every message after it.
//!
//! The first line is the header (`sessionId`, `projectHash`). The record does not carry a
//! question about a tool (a call is written when it ends), so none is shown from it; it does not
//! carry the end of a turn either, so none is drawn. A rewind and a `messages` that is shorter than
//! the view cannot take items away: the [`Draft`] model has no removal (see the pull request).

use serde_json::Value;
use std::{
    fs::File,
    io::{BufRead, BufReader, Read},
    path::{Path, PathBuf},
};

use super::Harness;
use crate::{
    draft::{Decoder, Draft},
    locate,
};
use soyeht_protocol::limits::RENDERED_VIEW_LINE_BYTES;

pub(super) const HARNESS: Harness = Harness {
    id: "registry.gemini",
    slug: "gemini",
    locate: find,
    decoder: || Box::new(Gemini),
};

/// Message kinds that are the harness's notes to the person (an update notice, a sign-in wait),
/// not the conversation.
const NOTES: &[&str] = &["info", "warning", "error"];

/// What the harness puts at the start of a `user` message the person did not write.
const INJECTED: &[&str] = &["<session_context>", "<hook_context>"];

/// The arguments of a call that say what it does, the first one the call has.
const ARGUMENTS: &[&str] = &[
    "command",
    "file_path",
    "absolute_path",
    "dir_path",
    "pattern",
    "path",
    "url",
    "query",
    "prompt",
];

/// The record of `session`: the file the harness names with the first 8 characters of the id, whose
/// header then says the whole id. Two sessions that share the 8 characters give none, not the
/// wrong one.
fn find(home: &Path, session: &str) -> Option<PathBuf> {
    let short: String = session.chars().take(8).collect();
    let suffix = format!("-{short}.jsonl");
    let tmp = home.join(".gemini").join("tmp");
    // The project folder, then `chats`.
    let found = locate::find(&tmp, session, 2, |file| {
        file.starts_with("session-") && file.ends_with(&suffix)
    })?;
    let Ok(file) = File::open(&found) else {
        return None;
    };
    let mut header = String::new();
    let mut reader = BufReader::new(file.take(RENDERED_VIEW_LINE_BYTES as u64));
    if reader.read_line(&mut header).is_err() {
        return None;
    }
    let header: Value = serde_json::from_str(&header).ok()?;
    (header["sessionId"].as_str() == Some(session)).then_some(found)
}

struct Gemini;

impl Decoder for Gemini {
    fn record(&mut self, _offset: u64, record: &Value, out: &mut Vec<Draft>) -> bool {
        if let Some(update) = record.get("$set") {
            if let Some(messages) = update["messages"].as_array() {
                for message in messages {
                    self::message(message, out);
                }
            }
            return update.is_object();
        }
        if record["$rewindTo"].is_string() {
            return true;
        }
        if record["id"].is_string() {
            return message(record, out);
        }
        // The header.
        record["sessionId"].is_string() && record["projectHash"].is_string()
    }
}

fn message(record: &Value, out: &mut Vec<Draft>) -> bool {
    let Some(id) = record["id"].as_str() else {
        return false;
    };
    let at = record["timestamp"].as_str().map(str::to_owned);
    let content = &record["content"];
    match record["type"].as_str().unwrap_or("") {
        "user" => {
            let text = text_of(content);
            if !text.is_empty()
                && !INJECTED
                    .iter()
                    .any(|mark| text.trim_start().starts_with(mark))
            {
                out.push(Draft::User {
                    id: id.to_owned(),
                    at,
                    text,
                });
            }
            // A turn the harness sends back to the model holds the answers of its calls.
            for response in parts(content, "functionResponse") {
                if let Some(call) = response["id"].as_str() {
                    out.push(Draft::ToolResult {
                        call_id: call.to_owned(),
                        failed: !response["response"]["error"].is_null(),
                    });
                }
            }
        }
        "gemini" => {
            let text = text_of(content);
            if !text.is_empty() {
                out.push(Draft::Assistant {
                    id: id.to_owned(),
                    at: at.clone(),
                    text,
                });
            }
            match record["toolCalls"].as_array() {
                Some(calls) => calls.iter().for_each(|call| tool(call, &at, out)),
                // A message the harness rebuilt from its history holds the calls as parts.
                None => parts(content, "functionCall")
                    .into_iter()
                    .for_each(|call| tool(call, &at, out)),
            }
        }
        other => return NOTES.contains(&other),
    }
    true
}

/// The call, and its end when its status says it ended: a call still running or waiting for the
/// person has none yet, and the message is written again when it ends.
fn tool(call: &Value, at: &Option<String>, out: &mut Vec<Draft>) {
    let Some(id) = call["id"].as_str() else {
        return;
    };
    let name = call["name"].as_str().unwrap_or("tool");
    let argument = ARGUMENTS
        .iter()
        .find_map(|key| call["args"][*key].as_str())
        .or_else(|| call["description"].as_str())
        .filter(|argument| !argument.is_empty());
    out.push(Draft::Tool {
        id: id.to_owned(),
        at: at.clone(),
        name: name.to_owned(),
        summary: argument.map_or_else(|| name.to_owned(), |argument| format!("{name} {argument}")),
    });
    let failed = match call["status"].as_str() {
        Some("success") => false,
        Some("error" | "cancelled") => true,
        _ => return,
    };
    out.push(Draft::ToolResult {
        call_id: id.to_owned(),
        failed,
    });
}

/// The text of a message's content: a string, or the text parts of a list (not the model's own
/// thoughts).
fn text_of(content: &Value) -> String {
    match content {
        Value::String(text) => text.clone(),
        Value::Array(list) => list
            .iter()
            .filter(|part| part["thought"].as_bool() != Some(true))
            .filter_map(|part| part["text"].as_str())
            .collect(),
        _ => String::new(),
    }
}

/// The `key` objects among the parts of a message's content.
fn parts<'a>(content: &'a Value, key: &str) -> Vec<&'a Value> {
    content
        .as_array()
        .into_iter()
        .flatten()
        .map(|part| &part[key])
        .filter(|part| part.is_object())
        .collect()
}
