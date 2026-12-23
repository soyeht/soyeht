//! The needs-you inbox (contract 24): every agent pane of every workspace with a state, the names
//! of its workspace and pane and one line of what the agent said.
//!
//! This is the Mac's `NeedsYouPolicy`. The cases both clients pass are
//! `contracts/vectors/needs-you.json`.

use crate::{agent::AgentView, markdown::plain_line};
use soyeht_protocol::{
    Pane, PaneMode, PaneState, TranscriptKind, TranscriptMessage, TranscriptRole, TurnStopReason,
    Workspace,
    client_policy::{CAPS_INBOX_SUMMARY_CHARS, StateDot},
};

/// The letter of the picker's shortcut, held with Shift and the application's command key.
pub const SHORTCUT_KEY: char = 'i';

/// The state of an agent pane in the inbox, in the order the picker lists them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    NeedsYou,
    Error,
    Working,
    Done,
}

impl State {
    /// The word of the state, which a row says and a line falls back to.
    pub fn label(self) -> &'static str {
        match self {
            Self::NeedsYou => "Needs you",
            Self::Error => "Error",
            Self::Working => "Working",
            Self::Done => "Done",
        }
    }

    /// The palette role of the state's dot.
    pub fn dot(self) -> StateDot {
        match self {
            Self::NeedsYou => StateDot::Accent,
            Self::Error => StateDot::Warning,
            Self::Working => StateDot::Success,
            Self::Done => StateDot::Muted,
        }
    }
}

/// What the person has not seen of the last turn of an agent pane.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unseen {
    Reply,
    Failure,
}

/// The first rule that holds decides (contract 24, section 1).
pub fn state_of(pane: PaneState, has_request: bool, unseen: Option<Unseen>) -> State {
    if has_request || pane == PaneState::WaitingForYou {
        return State::NeedsYou;
    }
    match pane {
        PaneState::Dead | PaneState::NoSignal => return State::Error,
        PaneState::Starting
        | PaneState::Working
        | PaneState::Cancelling
        | PaneState::Recovering => {
            return State::Working;
        }
        _ => {}
    }
    match unseen {
        Some(Unseen::Failure) => State::Error,
        Some(Unseen::Reply) => State::NeedsYou,
        None => State::Done,
    }
}

/// What a turn that ended leaves unseen when no view shows its pane (section 2).
pub fn unseen_after(reason: &TurnStopReason) -> Option<Unseen> {
    match reason {
        TurnStopReason::Cancelled => None,
        TurnStopReason::Error => Some(Unseen::Failure),
        _ => Some(Unseen::Reply),
    }
}

/// What a row's line is made from.
pub struct LineSource<'a> {
    pub request_title: Option<&'a str>,
    pub phrase: &'a str,
    pub messages: &'a [TranscriptMessage],
}

/// The one line of a row (section 3).
pub fn line(state: State, source: &LineSource) -> String {
    let phrase = source.phrase.trim();
    let reply = last_reply_line(source.messages);
    let title = source.request_title.map(str::trim);
    let order = if matches!(state, State::Working | State::Error) {
        [title, Some(phrase), reply.as_deref()]
    } else {
        [title, reply.as_deref(), Some(phrase)]
    };
    let chosen = order
        .into_iter()
        .flatten()
        .find(|text| !text.is_empty())
        .unwrap_or(state.label());
    clipped(chosen, CAPS_INBOX_SUMMARY_CHARS)
}

/// The last line of the newest reply of the agent that says something, as plain text: a reply is
/// Markdown, and the row is a line of it, not its asterisks (`contracts/vectors/plain-line.json`).
fn last_reply_line(messages: &[TranscriptMessage]) -> Option<String> {
    messages
        .iter()
        .rev()
        .filter(|message| {
            message.role == TranscriptRole::Assistant && message.kind == TranscriptKind::Message
        })
        .find_map(|message| {
            message
                .text
                .lines()
                .rev()
                .map(plain_line)
                .find(|line| !line.is_empty())
        })
}

/// `text` cut to `cap` characters, the last an ellipsis.
pub(crate) fn clipped(text: &str, cap: usize) -> String {
    if text.chars().count() <= cap {
        return text.to_owned();
    }
    let mut cut: String = text.chars().take(cap - 1).collect();
    cut.push('\u{2026}');
    cut
}

/// One agent pane of the inbox.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub pane_id: String,
    pub workspace_id: String,
    pub workspace_name: String,
    pub pane_name: String,
    pub state: State,
    pub summary: String,
}

/// What the picker lists.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Filter {
    All,
    NeedsYou,
    Working,
}

impl Filter {
    pub const ALL: [Self; 3] = [Self::All, Self::NeedsYou, Self::Working];

    pub fn title(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::NeedsYou => State::NeedsYou.label(),
            Self::Working => State::Working.label(),
        }
    }
}

/// The state of an agent pane, from what the window holds of it.
pub fn pane_state(pane: &Pane, view: Option<&AgentView>) -> State {
    let asked =
        view.is_some_and(|view| view.permission.is_some() || view.cards.elicitation.is_some());
    state_of(pane.state.clone(), asked, view.and_then(AgentView::unseen))
}

/// The rows of the inbox, in the order of the workspaces and of their panes.
pub fn rows<'a>(
    workspaces: &[Workspace],
    panes: &[Pane],
    view: impl Fn(&str) -> Option<&'a AgentView>,
) -> Vec<Row> {
    workspaces
        .iter()
        .flat_map(|workspace| {
            panes
                .iter()
                .filter(|pane| {
                    pane.mode == PaneMode::Agent && pane.workspace_id == workspace.workspace_id
                })
                .map(move |pane| (workspace, pane))
        })
        .map(|(workspace, pane)| {
            let held = view(&pane.pane_id);
            let state = pane_state(pane, held);
            let source = LineSource {
                request_title: held.and_then(|view| {
                    view.permission
                        .as_ref()
                        .map(|request| request.title.as_str())
                        .or_else(|| {
                            view.cards
                                .elicitation
                                .as_ref()
                                .map(|ask| ask.title.as_str())
                        })
                }),
                phrase: &pane.phrase,
                messages: held.map_or(&[], AgentView::messages),
            };
            Row {
                pane_id: pane.pane_id.clone(),
                workspace_id: workspace.workspace_id.clone(),
                workspace_name: workspace.name.clone(),
                pane_name: pane.name.clone(),
                state,
                summary: line(state, &source),
            }
        })
        .collect()
}

/// The row the picker has chosen after `step` rows down (negative: up), stopping at both ends: the
/// current one when it is listed, else the first. The picker clears `current` when the query or
/// the filter changes, so the first row is chosen then (contract 24, section 4).
pub fn choice<'a>(ids: &[&'a str], current: Option<&str>, step: isize) -> Option<&'a str> {
    let last = ids.len().checked_sub(1)?;
    let at = current
        .and_then(|current| ids.iter().position(|id| *id == current))
        .unwrap_or(0);
    ids.get(at.saturating_add_signed(step).min(last)).copied()
}

/// How many agent panes need the person.
pub fn count<'a>(panes: &[Pane], view: impl Fn(&str) -> Option<&'a AgentView>) -> usize {
    panes
        .iter()
        .filter(|pane| pane.mode == PaneMode::Agent)
        .filter(|pane| pane_state(pane, view(&pane.pane_id)) == State::NeedsYou)
        .count()
}

/// The rows the picker shows for a filter and what the person typed (section 4): ordered by
/// state, then as they came, those that hold every word of the query.
pub fn shown(rows: &[Row], filter: Filter, query: &str) -> Vec<Row> {
    let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
    let mut kept: Vec<&Row> = rows
        .iter()
        .filter(|row| match filter {
            Filter::All => true,
            Filter::NeedsYou => row.state == State::NeedsYou,
            Filter::Working => row.state == State::Working,
        })
        .filter(|row| {
            let text =
                format!("{} {} {}", row.workspace_name, row.pane_name, row.summary).to_lowercase();
            words.iter().all(|word| text.contains(word.as_str()))
        })
        .collect();
    // A stable sort keeps the workspaces' and panes' own order inside a state.
    kept.sort_by_key(|row| row.state as u8);
    kept.into_iter().cloned().collect()
}

#[cfg(test)]
mod tests;
