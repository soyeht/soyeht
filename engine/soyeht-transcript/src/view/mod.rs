//! The items of one pane's rendered view.

use crate::draft::{Draft, PermissionChoice};
use soyeht_protocol::{
    PermissionOption, RenderedItem, RenderedItemKind, ToolCall, ToolStatus, TurnStopReason,
    limits::{
        RENDERED_VIEW_CHOICE_KEYS_BYTES, RENDERED_VIEW_CHOICE_LABEL_CHARS, RENDERED_VIEW_CHOICES,
        RENDERED_VIEW_ITEM_BYTES, RENDERED_VIEW_PAGE_BYTES, RENDERED_VIEW_PAGE_ITEMS,
        RENDERED_VIEW_SUMMARY_CHARS, RENDERED_VIEW_WINDOW_ITEMS,
    },
};
use std::collections::VecDeque;

/// The longest id (the wire's `Id`), time and tool name kept, in characters.
const ID_CHARS: usize = 128;
const AT_CHARS: usize = 64;
const NAME_CHARS: usize = 64;

struct Held {
    seq: u64,
    /// The `seq` it had when it first appeared.
    order: u64,
    item: RenderedItem,
}

/// What a read of the view answers.
#[derive(Debug, PartialEq)]
pub struct Page {
    pub items: Vec<RenderedItem>,
    pub last_seq: u64,
    pub has_more: bool,
    pub earlier: bool,
    pub reset: bool,
    pub ignored: u32,
}

/// The items of a pane, in the order they first appeared, each with the `seq` of its newest
/// version. Bounded by [`RENDERED_VIEW_WINDOW_ITEMS`]: the oldest are let go.
#[derive(Default)]
pub struct View {
    held: VecDeque<Held>,
    next_seq: u64,
    /// The `seq` before which a client's copy is no longer true: the record was replaced, or the
    /// window let go an item that appeared after it, which that client can never get.
    reset_seq: u64,
    earlier: bool,
    ignored: u32,
}

impl View {
    /// Applies what a step of the tail found. `seq` goes up by one for every item that appears or
    /// changes, so a client that holds everything up to `seq` asks for what is above it, replaces
    /// the items it holds by `localId`, and keeps their places.
    pub fn apply(&mut self, drafts: Vec<Draft>, ignored: u32, reset: bool, earlier: bool) {
        if reset {
            self.held.clear();
            // The reset takes a `seq` of its own, so a client that read after it is never told to
            // reset again, even when the view holds nothing yet.
            self.next_seq += 1;
            self.reset_seq = self.next_seq;
            self.ignored = 0;
            // What the old record had before its first item is not this one's.
            self.earlier = false;
        }
        self.earlier |= earlier;
        self.ignored = self.ignored.saturating_add(ignored);
        for draft in drafts {
            self.draft(draft);
        }
    }

    /// Whether the view holds any item.
    pub fn holds(&self) -> bool {
        !self.held.is_empty()
    }

    /// Whether the view holds the item `local_id`.
    pub fn holds_item(&self, local_id: &str) -> bool {
        self.held.iter().any(|held| held.item.local_id == local_id)
    }

    /// Whether the view holds a question that waits, or one that appeared or changed above
    /// `after`: a client that holds the items up to `after` has not seen it as it is.
    pub fn asked_since(&self, after: u64) -> bool {
        self.held.iter().any(|held| {
            held.item.kind == RenderedItemKind::PermissionRequest
                && (held.seq > after
                    || held
                        .item
                        .tool
                        .as_ref()
                        .is_some_and(|tool| tool.status == ToolStatus::Pending))
        })
    }

    /// The newest `seq`: 0 for a view that holds nothing yet.
    pub fn last_seq(&self) -> u64 {
        self.next_seq
    }

    /// The items above `after` (all, when none), by `seq`, at most `limit` (and
    /// [`RENDERED_VIEW_PAGE_ITEMS`]) and at most [`RENDERED_VIEW_PAGE_BYTES`] as they are sent,
    /// but one at least. `has_more` says the page stopped before the last item above `after`.
    pub fn page(&self, after: Option<u64>, limit: Option<usize>) -> Page {
        // A cursor the view never issued (it is above the newest `seq`) belongs to a copy of a
        // view the engine no longer has: the client takes the page whole.
        let unissued = after.is_some_and(|after| after > self.next_seq);
        let after = after.filter(|_| !unissued);
        let floor = after.unwrap_or(0);
        let mut newer: Vec<&Held> = self.held.iter().filter(|held| held.seq > floor).collect();
        newer.sort_by_key(|held| held.seq);
        let limit = limit
            .unwrap_or(RENDERED_VIEW_PAGE_ITEMS)
            .clamp(1, RENDERED_VIEW_PAGE_ITEMS);
        let mut bytes = 0;
        let mut items = Vec::new();
        for held in &newer {
            // An item that cannot be measured is counted as the most one can hold.
            let size = serde_json::to_vec(&held.item)
                .map_or(RENDERED_VIEW_ITEM_BYTES, |raw| raw.len() + 1);
            if items.len() == limit
                || (!items.is_empty() && bytes + size > RENDERED_VIEW_PAGE_BYTES)
            {
                break;
            }
            bytes += size;
            items.push(held.item.clone());
        }
        Page {
            has_more: items.len() < newer.len(),
            items,
            last_seq: self.next_seq,
            earlier: self.earlier,
            reset: unissued || after.is_some_and(|after| after < self.reset_seq),
            ignored: self.ignored,
        }
    }

    fn draft(&mut self, mut draft: Draft) {
        bound(&mut draft);
        match draft {
            Draft::User { id, at, text } => {
                self.put(id, RenderedItemKind::UserMessage, at, |item| {
                    set_text(item, &text)
                });
            }
            Draft::Assistant { id, at, text } => {
                self.put(id, RenderedItemKind::AssistantText, at, |item| {
                    set_text(item, &text)
                });
            }
            Draft::Tool {
                id,
                at,
                name,
                summary,
            } => {
                let tool = ToolCall {
                    tool_call_id: id.clone(),
                    title: cut_chars(&summary, RENDERED_VIEW_SUMMARY_CHARS),
                    kind: Some(name),
                    status: ToolStatus::InProgress,
                    content: None,
                    locations: Vec::new(),
                    raw_input: None,
                    raw_output: None,
                };
                self.put(id, RenderedItemKind::ToolCall, at, |item| {
                    // A call written again keeps the status it reached.
                    let reached = item.tool.as_ref().map(|held| held.status.clone());
                    item.tool = Some(ToolCall {
                        status: reached.unwrap_or(tool.status.clone()),
                        ..tool.clone()
                    });
                });
            }
            Draft::ToolResult { call_id, failed } => self.settle(&call_id, failed),
            Draft::Permission {
                id,
                at,
                call_id,
                name,
                summary,
                truncated,
                choices,
            } => {
                let tool = ToolCall {
                    tool_call_id: call_id,
                    title: cut_chars(&summary, RENDERED_VIEW_SUMMARY_CHARS),
                    kind: Some(name),
                    status: ToolStatus::Pending,
                    content: None,
                    locations: Vec::new(),
                    raw_input: None,
                    raw_output: None,
                };
                // A question about a line the person was not shown whole offers no answer.
                let shown = if truncated { &[][..] } else { &choices[..] };
                self.put(id, RenderedItemKind::PermissionRequest, at, |item| {
                    item.tool = Some(tool.clone());
                    item.options = Some(shown.iter().map(option).collect());
                    item.truncated = truncated.then_some(true);
                });
            }
            Draft::Truncate { after } => self.truncate(after.as_deref()),
            Draft::TurnEnd { id, at, reason } => {
                if reason == TurnStopReason::Cancelled {
                    self.stop_running();
                }
                self.put(id, RenderedItemKind::TurnEnd, at, |item| {
                    item.stop_reason = Some(reason.clone());
                });
            }
        }
    }

    /// Drops the items after `after` (all, when none) and starts the clients' copy again: no item
    /// can be told gone by a newer version, so the view takes a `seq` for the reset and gives every
    /// item that is left a newer one, and a client that read before it is told to take the page
    /// whole.
    fn truncate(&mut self, after: Option<&str>) {
        let keep = after
            .and_then(|id| self.held.iter().position(|held| held.item.local_id == id))
            .map_or(0, |position| position + 1);
        if after.is_some() && keep == 0 {
            self.earlier = true;
        }
        self.held.truncate(keep);
        self.next_seq += 1;
        self.reset_seq = self.next_seq;
        for held in &mut self.held {
            self.next_seq += 1;
            held.seq = self.next_seq;
            held.item.seq = self.next_seq.to_string();
        }
    }

    /// The tool call `call_id` ended: the call, and a question held about it, are settled. A call
    /// the view does not hold (it began before the bytes read) is nothing to settle.
    fn settle(&mut self, call_id: &str, failed: bool) {
        let status = if failed {
            ToolStatus::Failed
        } else {
            ToolStatus::Completed
        };
        let targets: Vec<String> = self
            .held
            .iter()
            .filter(|held| {
                held.item
                    .tool
                    .as_ref()
                    .is_some_and(|tool| tool.tool_call_id == call_id)
            })
            .map(|held| held.item.local_id.clone())
            .collect();
        for id in targets {
            let kind = self.kind_of(&id);
            if let Some(kind) = kind {
                self.put(id, kind, None, |item| {
                    if let Some(tool) = item.tool.as_mut() {
                        tool.status = status.clone();
                    }
                    // Answered: nothing is left to choose.
                    if item.options.is_some() {
                        item.options = Some(Vec::new());
                    }
                });
            }
        }
    }

    /// The turn was interrupted: the calls no record ended stopped with it.
    fn stop_running(&mut self) {
        let mut running = Vec::new();
        for held in &self.held {
            let Some(tool) = held.item.tool.as_ref() else {
                continue;
            };
            let open = match held.item.kind {
                RenderedItemKind::ToolCall => tool.status == ToolStatus::InProgress,
                RenderedItemKind::PermissionRequest => tool.status == ToolStatus::Pending,
                _ => false,
            };
            if open && !running.contains(&tool.tool_call_id) {
                running.push(tool.tool_call_id.clone());
            }
        }
        for call_id in running {
            self.settle(&call_id, true);
        }
    }

    fn kind_of(&self, id: &str) -> Option<RenderedItemKind> {
        self.held
            .iter()
            .find(|held| held.item.local_id == id)
            .map(|held| held.item.kind.clone())
    }

    /// Makes or changes the item `id`, and gives it the next `seq`.
    fn put(
        &mut self,
        id: String,
        kind: RenderedItemKind,
        at: Option<String>,
        fill: impl FnOnce(&mut RenderedItem),
    ) {
        self.next_seq += 1;
        let seq = self.next_seq;
        let position = self.held.iter().position(|held| held.item.local_id == id);
        let held = match position {
            Some(position) => &mut self.held[position],
            None => {
                while self.held.len() >= RENDERED_VIEW_WINDOW_ITEMS {
                    if let Some(gone) = self.held.pop_front() {
                        self.reset_seq = self.reset_seq.max(gone.order);
                    }
                    self.earlier = true;
                }
                self.held.push_back(Held {
                    seq,
                    order: seq,
                    item: RenderedItem {
                        local_id: id,
                        seq: seq.to_string(),
                        order: seq.to_string(),
                        kind,
                        at: None,
                        text: None,
                        truncated: None,
                        tool: None,
                        options: None,
                        stop_reason: None,
                    },
                });
                let last = self.held.len() - 1;
                &mut self.held[last]
            }
        };
        held.seq = seq;
        held.item.seq = seq.to_string();
        if at.is_some() {
            held.item.at = at;
        }
        fill(&mut held.item);
    }
}

/// Cuts what a harness names (ids, times, a tool's name) to what the wire allows, so that no one
/// item can pass the schema or the frame whatever a record says.
fn bound(draft: &mut Draft) {
    let clip_id = |id: &mut String| *id = clip(id, ID_CHARS);
    let clip_at = |at: &mut Option<String>| {
        if let Some(at) = at {
            *at = clip(at, AT_CHARS);
        }
    };
    match draft {
        Draft::User { id, at, .. }
        | Draft::Assistant { id, at, .. }
        | Draft::TurnEnd { id, at, .. } => {
            clip_id(id);
            clip_at(at);
        }
        Draft::Tool { id, at, name, .. } => {
            clip_id(id);
            clip_at(at);
            *name = clip(name, NAME_CHARS);
        }
        Draft::ToolResult { call_id, .. } => clip_id(call_id),
        Draft::Permission {
            id,
            at,
            call_id,
            name,
            choices,
            ..
        } => {
            clip_id(id);
            clip_at(at);
            clip_id(call_id);
            *name = clip(name, NAME_CHARS);
            bound_choices(choices);
        }
        Draft::Truncate { after } => {
            if let Some(after) = after {
                clip_id(after);
            }
        }
    }
}

/// Keeps the answers a client may be given: an answer whose keys are empty or longer than the wire
/// allows is dropped whole, never cut (cut keys would type something else), and so is every answer
/// past the most one question offers; a name is cut to what the wire allows.
fn bound_choices(choices: &mut Vec<PermissionChoice>) {
    choices.retain(|choice| {
        !choice.keys.is_empty() && choice.keys.len() <= RENDERED_VIEW_CHOICE_KEYS_BYTES
    });
    choices.truncate(RENDERED_VIEW_CHOICES);
    for choice in choices {
        choice.label = clip(&choice.label, RENDERED_VIEW_CHOICE_LABEL_CHARS);
    }
}

/// `text` as its first `limit` characters.
fn clip(text: &str, limit: usize) -> String {
    text.chars().take(limit).collect()
}

fn option(choice: &PermissionChoice) -> PermissionOption {
    PermissionOption {
        option_id: choice.keys.clone(),
        kind: choice.kind.clone(),
        name: choice.label.clone(),
    }
}

fn set_text(item: &mut RenderedItem, text: &str) {
    let (cut, truncated) = cut_bytes(text, RENDERED_VIEW_ITEM_BYTES);
    item.text = Some(cut);
    item.truncated = truncated.then_some(true);
}

/// `text` cut to at most `limit` bytes at a character, and whether it was cut.
fn cut_bytes(text: &str, limit: usize) -> (String, bool) {
    if text.len() <= limit {
        return (text.to_owned(), false);
    }
    let end = (0..=limit)
        .rev()
        .find(|index| text.is_char_boundary(*index))
        .unwrap_or(0);
    (text[..end].to_owned(), true)
}

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn cut_chars(text: &str, limit: usize) -> String {
    one_line(text).chars().take(limit).collect()
}

/// Whether `summary` is not all there is to see of it on one line, which a question about it
/// must not offer a yes for: it is longer than the line the view shows, or it is not one plain
/// line (a line break, a control or format character, an invisible or direction-changing one, a
/// blank that is not a space or a tab). What a person reads there is then not what runs: `echo ok #`, a line
/// break and a command after it read as a comment.
pub fn summary_cut(summary: &str) -> bool {
    one_line(summary).chars().count() > RENDERED_VIEW_SUMMARY_CHARS
        || summary.chars().any(hides_something)
}

/// Whether `character` can make a line read other than it runs.
fn hides_something(character: char) -> bool {
    match character {
        ' ' | '\t' => false,
        character if character.is_control() || character.is_whitespace() => true,
        // The format characters of Unicode, and the others that draw nothing: they make a line
        // read as another one or change the direction of the text.
        '\u{ad}' | '\u{34f}' | '\u{61c}' | '\u{6dd}' | '\u{70f}' | '\u{8e2}' | '\u{feff}' => true,
        '\u{600}'..='\u{605}' | '\u{890}'..='\u{891}' | '\u{115f}'..='\u{1160}' => true,
        '\u{17b4}'..='\u{17b5}' | '\u{180b}'..='\u{180f}' | '\u{200b}'..='\u{200f}' => true,
        '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{3164}' | '\u{ffa0}' => true,
        '\u{fe00}'..='\u{fe0f}' | '\u{fff9}'..='\u{fffb}' | '\u{110bd}' | '\u{110cd}' => true,
        '\u{13430}'..='\u{1343f}' | '\u{1bca0}'..='\u{1bca3}' | '\u{1d173}'..='\u{1d17a}' => true,
        '\u{e0000}'..='\u{e0fff}' => true,
        _ => false,
    }
}

#[cfg(test)]
mod tests;
