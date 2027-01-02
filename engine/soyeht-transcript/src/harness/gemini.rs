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
//! carry the end of a turn either, so none is drawn. A rewind, and a `messages` that no longer starts
//! with the conversation the decoder holds, say [`Draft::Truncate`] after the last item of the
//! message that stays; so the decoder keeps, for each message, the ids of the items it gave.

use serde_json::Value;
use std::{
    fs::File,
    io::{self, BufRead, BufReader, Read},
    path::{Path, PathBuf},
};

use super::{Dialog, Harness, Prompt};
use crate::{
    draft::{Decoder, Draft},
    locate,
};
use soyeht_protocol::{
    PermissionOptionKind,
    limits::{RENDERED_VIEW_LINE_BYTES, RENDERED_VIEW_WINDOW_ITEMS},
};

pub(super) const HARNESS: Harness = Harness {
    id: "registry.gemini",
    slug: "gemini",
    locate: find,
    decoder: || Box::new(Gemini::default()),
    dialog: Dialog {
        // From 0.60.0 the program is given no hook (ADR 0194, "Gemini CLI from 0.60.0").
        told_by_every_release: false,
        // Seen in the program's own dialog (ADR 0194): `1` is "Allow once" and Esc "No", in the
        // dialog of a shell command. The dialogs of an edit, a fetch, a tool of a server, a plan
        // or a question to the person list other options. Gemini tells the questions of all the
        // calls of one reply at once and shows them one at a time.
        tools: &["run_shell_command"],
        answers: &[
            super::Answer {
                keys: "1",
                label: "Allow once",
                kind: PermissionOptionKind::AllowOnce,
            },
            super::Answer {
                keys: "\u{1b}",
                label: "No",
                kind: PermissionOptionKind::RejectOnce,
            },
        ],
        shown: Some(&crate::shown::ShownDialog::Boxed {
            header: "? Shell",
            question: "Allow execution of [Shell]?",
            allow: "1. Allow once",
        }),
        at_once: true,
    },
    prompt: Prompt::UNSEEN,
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
fn find(home: &Path, session: &str) -> io::Result<Option<PathBuf>> {
    let short: String = session.chars().take(8).collect();
    let suffix = format!("-{short}.jsonl");
    let tmp = home.join(".gemini").join("tmp");
    // The project folder, then `chats`.
    let Some(found) = locate::find(&tmp, session, 2, |file| {
        file.starts_with("session-") && file.ends_with(&suffix)
    })?
    else {
        return Ok(None);
    };
    let mut header = String::new();
    BufReader::new(File::open(&found)?.take(RENDERED_VIEW_LINE_BYTES as u64))
        .read_line(&mut header)?;
    // A header that is not JSON names no session: not this one.
    let Ok(header) = serde_json::from_str::<Value>(&header) else {
        return Ok(None);
    };
    Ok((header["sessionId"].as_str() == Some(session)).then_some(found))
}

/// A message the decoder has read, its fingerprint, and the ids of the items it gave the view.
struct Held {
    id: String,
    print: u64,
    items: Vec<String>,
}

/// The conversation as the record says it now, oldest first, bounded as the view is.
#[derive(Default)]
struct Gemini {
    held: Vec<Held>,
}

impl Decoder for Gemini {
    fn record(&mut self, _offset: u64, record: &Value, out: &mut Vec<Draft>) -> bool {
        if let Some(update) = record.get("$set") {
            if let Some(messages) = update["messages"].as_array() {
                self.replace(messages, out);
            }
            return update.is_object();
        }
        if let Some(target) = record["$rewindTo"].as_str() {
            // A message that is not held is older than what was read: the harness drops the whole
            // conversation then, and so does the view.
            let at = self.held.iter().position(|held| held.id == target);
            self.cut(at.unwrap_or(0), out);
            return true;
        }
        if record["id"].is_string() {
            return self.read(record, out);
        }
        // The header.
        record["sessionId"].is_string() && record["projectHash"].is_string()
    }
}

impl Gemini {
    /// Reads one message and remembers the items it gave. A message held already is the same message
    /// written again, and keeps its place.
    fn read(&mut self, record: &Value, out: &mut Vec<Draft>) -> bool {
        let from = out.len();
        let known = message(record, out);
        let Some(id) = record["id"].as_str().filter(|_| known) else {
            return known;
        };
        let print = crate::listing::fingerprint(record);
        let items: Vec<String> = out[from..].iter().filter_map(item_id).collect();
        match self.held.iter_mut().find(|held| held.id == id) {
            Some(held) => {
                held.print = print;
                held.items = items;
            }
            None => {
                self.held.push(Held {
                    id: id.to_owned(),
                    print,
                    items,
                });
            }
        }
        let mut total: usize = self.held.iter().map(|held| held.items.len()).sum();
        while self.held.len() > RENDERED_VIEW_WINDOW_ITEMS
            || (self.held.len() > 1 && total > RENDERED_VIEW_WINDOW_ITEMS)
        {
            total -= self.held.remove(0).items.len();
        }
        true
    }

    /// The conversation is now `messages`, of which only the newest window matters. What the
    /// decoder holds is lined up with that window: what matches stays, the rest of what is held
    /// goes, and only messages that are new or changed are decoded.
    fn replace(&mut self, messages: &[Value], out: &mut Vec<Draft>) {
        // The window is counted as `read` counts what it holds, by messages and by their items: one
        // that began at an older message would never line up, and the view would start again.
        let mut total = 0;
        let mut entries: Vec<(&str, &Value)> = messages
            .iter()
            .rev()
            .filter_map(|message| Some((message["id"].as_str()?, message)))
            .take(RENDERED_VIEW_WINDOW_ITEMS)
            .enumerate()
            .take_while(|(index, (_, message))| {
                total += items_of(message).len();
                *index == 0 || total <= RENDERED_VIEW_WINDOW_ITEMS
            })
            .map(|(_, entry)| entry)
            .collect();
        entries.reverse();
        if let Some(shift) = (entries.len() < messages.len())
            .then(|| entries.first())
            .flatten()
            .and_then(|(first, _)| self.held.iter().position(|held| held.id == *first))
        {
            self.held.drain(..shift);
        }
        let last = self.held.len().saturating_sub(1);
        let shared = self
            .held
            .iter()
            .enumerate()
            .zip(&entries)
            .take_while(|((index, held), (id, record))| {
                held.id == *id
                    && (held.print == crate::listing::fingerprint(record) || {
                        // What is new at the end of the last one comes after all that is shown.
                        let items = items_of(record);
                        held.items == items || (*index == last && items.starts_with(&held.items))
                    })
            })
            .count();
        if shared < self.held.len() {
            self.cut(shared, out);
        }
        for (id, message) in entries {
            let print = crate::listing::fingerprint(message);
            let unchanged = self.held.iter().any(|h| h.id == id && h.print == print);
            if !unchanged {
                self.read(message, out);
            }
        }
    }

    /// Drops the messages from `keep` on, and tells the view to drop their items: everything after
    /// the last item of the messages that stay.
    fn cut(&mut self, keep: usize, out: &mut Vec<Draft>) {
        self.held.truncate(keep);
        let after = self
            .held
            .iter()
            .rev()
            .find_map(|held| held.items.last().cloned());
        out.push(Draft::Truncate { after });
    }
}

/// The ids of the items `record` produces, when it is a known message.
fn items_of(record: &Value) -> Vec<String> {
    let mut drafts = Vec::new();
    message(record, &mut drafts);
    drafts.iter().filter_map(item_id).collect()
}

/// The id of the item a draft makes, when it makes one.
fn item_id(draft: &Draft) -> Option<String> {
    match draft {
        Draft::User { id, .. } | Draft::Assistant { id, .. } | Draft::Tool { id, .. } => {
            Some(id.clone())
        }
        _ => None,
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
