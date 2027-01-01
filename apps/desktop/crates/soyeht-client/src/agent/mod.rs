//! What the client knows about an agent pane: its transcript, the request waiting for an
//! answer, and the composer's control row built from the harness's own options.
//!
//! Every update the engine pushes carries the whole message it changes, so folding an update in
//! replaces the message with the same `localId`.

use crate::{
    Error, Result,
    cards::CardState,
    markdown::plain_line,
    switch::{self, HarnessSwitchView},
};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use soyeht_protocol::{
    AgentMessageUpdateKind, AgentThoughtUpdateKind, ConfigOption, ConfigValue, Pane, PaneState,
    PaneUpdateEvent, PermissionRequest, PlanStatus, TerminalOutput, ToolCall, ToolStatus,
    TranscriptKind, TranscriptMessage, TranscriptRole, client_policy::CAPS_TICKER_HISTORY,
};
use std::{
    collections::HashMap,
    path::Path,
    time::{Duration, Instant},
};

/// The messages of a transcript the view draws; earlier ones stay in the replica.
pub const TAIL: usize = 200;
/// What stands between two entries of the header ticker.
pub const TICKER_SEPARATOR: &str = "   \u{2022}   ";

/// When the running turn started, as this device saw it: the engine does not report a turn's
/// start, so the clock notes the moment the active prompt first appeared.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TurnClock {
    prompt: Option<String>,
    started: Option<Instant>,
}

impl TurnClock {
    /// The pane says `prompt` is the one being answered (none when it is not answering one).
    pub fn observe(&mut self, prompt: Option<&str>, now: Instant) {
        if prompt == self.prompt.as_deref() {
            return;
        }
        self.prompt = prompt.map(str::to_owned);
        self.started = prompt.map(|_| now);
    }

    pub fn elapsed(&self, now: Instant) -> Option<Duration> {
        self.started
            .map(|started| now.saturating_duration_since(started))
    }
}

/// A turn's length as the header shows it: "2m 5s", or "1h 3m" from an hour on.
pub fn elapsed_text(elapsed: Duration) -> String {
    let seconds = elapsed.as_secs();
    let (hours, minutes) = (seconds / 3_600, seconds % 3_600 / 60);
    if hours > 0 {
        format!("{hours}h {minutes}m")
    } else {
        format!("{minutes}m {}s", seconds % 60)
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct AgentView {
    /// Changed only by [`AgentView::merge`] and [`AgentView::merge_page`], which note each change
    /// in `revisions`.
    messages: Vec<TranscriptMessage>,
    /// When each message last changed, as a number that never repeats within the view: the view
    /// tells a frame which rows changed without the frame reading their content.
    revisions: HashMap<String, u64>,
    edits: u64,
    /// Whether the conversation is on screen, which sets how much of it is held.
    shown: bool,
    /// Something other than a screen follows the conversation (an avatar that reads it aloud, or
    /// relays it): it is kept as if shown, so its growing replies are not skipped.
    followed: bool,
    /// The message the person is looking at while they read back; none at the newest.
    viewing: Option<String>,
    /// Whether the newest page was read again since the pane was shown.
    refilled: bool,
    /// A turn ended while the pane was not shown.
    stale: bool,
    /// The page that covers it was asked for.
    reading: bool,
    /// A number that changes each time the pane is read again for a reason of its own (a
    /// connection began, its session was loaded again, something began to follow it): what a
    /// follower looks at tells a read that landed between two looks from none.
    read_epoch: u64,
    /// How many times the page that covers it was asked for since the pane was marked: a read that
    /// does not land is asked again, a few times (`AgentView::retry_read`).
    read_tries: usize,
    /// The session was opened again: the next newest page of the epoch replaces what is held,
    /// as on the Mac, instead of being folded into it.
    replacing: bool,
    /// The read epoch at which the conversation was last replaced: a page asked for before it
    /// is not of this conversation.
    replaced_epoch: u64,
    /// How long the running turn has been going.
    pub turn: TurnClock,
    /// The request the agent is waiting on, if any.
    pub permission: Option<PermissionRequest>,
    /// Why the session is not usable, when the engine said so.
    pub notice: Option<String>,
    /// The queue, the question, the sign-in and the paging behind the cards.
    pub cards: CardState,
    /// The pane's last switch to another harness.
    pub harness_switch: Option<HarnessSwitchView>,
    /// The request of a switch this window sent and has not seen started.
    pub switch_request: Option<switch::Request>,
    /// How many switches of the pane were started while it was held here.
    pub switches_started: u32,
}

impl AgentView {
    pub fn messages(&self) -> &[TranscriptMessage] {
        &self.messages
    }

    /// A number that is different each time the message `local_id` changes (0 for one the view
    /// does not hold). It costs one lookup, however long the message is.
    pub fn revision_of(&self, local_id: &str) -> u64 {
        self.revisions.get(local_id).copied().unwrap_or(0)
    }

    /// Folds an update in: a new message is inserted at its place and a known one is replaced,
    /// as the update carries the whole message.
    pub fn merge(&mut self, message: TranscriptMessage) -> Result<()> {
        let held = self.messages.len();
        self.fold(message, |_, _| true)?;
        // A replaced message adds nothing to trim.
        if self.messages.len() > held {
            self.trim(held::Limits::default(), false);
        }
        Ok(())
    }

    /// Folds a fetched page in. Nothing already known is dropped, and a known message that is
    /// further along stays: the page may have been read before the updates that arrived while it
    /// was on its way.
    pub fn merge_page(&mut self, page: Vec<TranscriptMessage>) -> Result<()> {
        page.into_iter()
            .try_for_each(|message| self.fold(message, supersedes))?;
        self.trim(held::Limits::default(), false);
        Ok(())
    }

    /// Puts `message` at its place, replacing the known one with its `localId` when `replaces` says
    /// so.
    fn fold(
        &mut self,
        message: TranscriptMessage,
        replaces: fn(&TranscriptMessage, &TranscriptMessage) -> bool,
    ) -> Result<()> {
        let message = held::light(message);
        let order = sequence(&message)?;
        if let Some(index) = self
            .messages
            .iter()
            .rposition(|known| known.local_id == message.local_id)
        {
            if !replaces(&message, &self.messages[index]) || self.messages[index] == message {
                return Ok(());
            }
            // The replacement goes where its sequence puts it, as on the Mac.
            self.messages.remove(index);
        }
        let at = self.messages.partition_point(|held| {
            sequence(held)
                .is_ok_and(|held_order| (held_order, &held.local_id) < (order, &message.local_id))
        });
        self.edits += 1;
        self.revisions.insert(message.local_id.clone(), self.edits);
        self.messages.insert(at, message);
        Ok(())
    }

    /// The messages to draw: the last `limit`, and how many earlier ones are left out.
    pub fn tail(&self, limit: usize) -> (&[TranscriptMessage], usize) {
        let hidden = self.messages.len().saturating_sub(limit);
        (&self.messages[hidden..], hidden)
    }

    /// What the header's ticker says, newest first: the plan step in progress (while the turn runs)
    /// with the latest tool call, the tool calls before it, then the session's title. An entry that
    /// an earlier one already says is left out, so the same file read twice is told once. `root` is
    /// the folder of the pane's workspace, which paths are shown against.
    pub fn ticker(&self, pane: &Pane, root: Option<&Path>) -> Vec<String> {
        let tools: Vec<&ToolCall> = self.tools().collect();
        let mut items = Vec::new();
        let mut now = Vec::new();
        if pane.state.is_turn_running()
            && let Some(plan) = self
                .latest_turn()
                .rev()
                .find(|message| message.kind == TranscriptKind::Plan)
                .and_then(|message| message.plan.as_ref())
        {
            let step = plan
                .iter()
                .position(|entry| entry.status == PlanStatus::InProgress)
                .or_else(|| {
                    plan.iter()
                        .position(|entry| entry.status == PlanStatus::Pending)
                });
            if let Some(step) = step {
                now.push(format!(
                    "Step {}/{}: {}",
                    step + 1,
                    plan.len(),
                    plain_line(&plan[step].content)
                ));
            }
        }
        now.extend(tools.first().map(|tool| action::describe(tool, root)));
        let current = !now.is_empty();
        if current {
            items.push(now.join(" \u{b7} "));
        }
        items.extend(
            tools
                .iter()
                .skip(usize::from(current))
                .take(CAPS_TICKER_HISTORY)
                .map(|tool| action::describe(tool, root)),
        );
        // The title is the agent's own words, in Markdown like its replies.
        let title = pane
            .title
            .as_deref()
            .map(plain_line)
            .filter(|title| !title.is_empty());
        items.extend(title);
        let mut told: Vec<String> = Vec::new();
        for item in items {
            if !told.contains(&item) {
                told.push(item);
            }
        }
        told
    }

    /// The messages since the person's last prompt. An earlier turn's tool calls and plan say
    /// nothing about what the agent is doing now, so a new turn starts the ticker clean. What a
    /// subagent does is told under its own row, never as the agent's work.
    fn latest_turn(&self) -> impl DoubleEndedIterator<Item = &TranscriptMessage> {
        let own = |message: &&TranscriptMessage| message.subagent_id.is_none();
        let start = self.messages.iter().rposition(|message| {
            own(&message)
                && message.role == TranscriptRole::User
                && message.kind == TranscriptKind::Message
        });
        self.messages[start.map_or(0, |index| index + 1)..]
            .iter()
            .filter(own)
    }

    /// The latest turn's tool calls, newest first, for callers that list more than the current
    /// one. A failure that a later call of the same turn got past is left out: the retry
    /// succeeded, so the header no longer reports it.
    pub fn tools(&self) -> impl Iterator<Item = &ToolCall> {
        let mut recovered = false;
        self.latest_turn()
            .rev()
            .filter_map(|message| message.tool.as_ref())
            .filter(move |tool| {
                let keep = !(recovered && tool.status == ToolStatus::Failed);
                recovered |= tool.status == ToolStatus::Completed;
                keep
            })
            .take(1 + CAPS_TICKER_HISTORY)
    }

    /// The share of the context window the last usage report says is in use.
    pub fn context_fraction(&self) -> Option<f64> {
        let usage = self
            .messages
            .iter()
            .rev()
            .take_while(|message| message.kind != TranscriptKind::Handover)
            .find_map(|message| message.usage.as_ref())?;
        let (Ok(used), Ok(size)) = (
            usage.total_tokens.parse::<f64>(),
            usage.context_size.as_ref()?.parse::<f64>(),
        ) else {
            return None;
        };
        (size > 0.0).then(|| (used / size).clamp(0.0, 1.0))
    }
}

/// What names a message among all that the window shows, and so what names its blocks'
/// selections, copy buttons and click targets: the window shows several panes, and a message id
/// is only the conversation's own.
pub fn owner_of(pane_id: &str, local_id: &str) -> String {
    format!("{pane_id}-{local_id}")
}

/// The text of a command's output, as the Mac shows it: the bytes the engine kept, read as UTF-8
/// (what is not valid becomes the replacement character). Output that is not base64 is empty.
pub fn terminal_text(output: &TerminalOutput) -> String {
    STANDARD
        .decode(&output.bytes)
        .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
        .unwrap_or_default()
}

fn sequence(message: &TranscriptMessage) -> Result<u64> {
    message
        .seq
        .parse()
        .map_err(|_| Error::Invalid("a transcript message has a sequence that is not a decimal"))
}

/// How far a tool call has got.
fn progress(status: &ToolStatus) -> u8 {
    match status {
        ToolStatus::Pending => 0,
        // A status this build does not know is shown as under way.
        ToolStatus::InProgress | ToolStatus::Unknown => 1,
        ToolStatus::Completed | ToolStatus::Failed | ToolStatus::Cancelled => 2,
    }
}

/// Whether `incoming` is at least as far along as `known`: a finished message beats an unfinished
/// one, a longer text beats a shorter one, a tool call further on beats one behind, and a command
/// output with more bytes beats one with fewer (its text is empty; the output is in `terminal`).
fn supersedes(incoming: &TranscriptMessage, known: &TranscriptMessage) -> bool {
    if incoming.complete != known.complete {
        return incoming.complete;
    }
    if incoming.complete {
        return true;
    }
    match (
        &incoming.tool,
        &known.tool,
        &incoming.terminal,
        &known.terminal,
    ) {
        (Some(new), Some(old), _, _) => progress(&new.status) >= progress(&old.status),
        (_, _, Some(new), Some(old)) => new.bytes.len() >= old.bytes.len(),
        _ => incoming.text.len() >= known.text.len(),
    }
}

/// A message with only the fields every kind has.
fn base(
    local_id: String,
    generation: u32,
    seq: String,
    (role, kind): (TranscriptRole, TranscriptKind),
    text: String,
    complete: bool,
) -> TranscriptMessage {
    TranscriptMessage {
        local_id,
        generation,
        seq,
        role,
        kind,
        text,
        complete,
        prompt_id: None,
        tool: None,
        terminal: None,
        plan: None,
        usage: None,
        agent_message: None,
        subagent: None,
        subagent_id: None,
        attachments: None,
    }
}

const ASSISTANT: TranscriptRole = TranscriptRole::Assistant;

/// The tool call of an update of either version as a transcript message.
macro_rules! tool_event {
    ($value:expr) => {{
        let value = $value;
        tool_entry(
            value.pane_id,
            value.local_id,
            value.generation,
            value.seq,
            value.tool,
            value.subagent_id,
        )
    }};
}

/// Whether an update still on the wire is the growing text of a reply or a thought: it carries
/// the whole text so far, so a client that does not show the pane can leave it for the reload.
/// A finished message, a tool call, a subagent, a plan and usage are not.
pub fn is_growing_text(params: &serde_json::Value) -> bool {
    let kind = params.get("kind").cloned().unwrap_or_default();
    params.get("complete") == Some(&serde_json::Value::Bool(false))
        && (matches!(
            serde_json::from_value(kind.clone()),
            Ok(AgentMessageUpdateKind::AgentMessageChunk)
        ) || matches!(
            serde_json::from_value(kind),
            Ok(AgentThoughtUpdateKind::AgentThoughtChunk)
        ))
}

/// The pane an update belongs to and the message it leaves behind. Terminal output and subagent
/// runs arrive with the transcript instead.
pub fn message_of(update: PaneUpdateEvent) -> Option<(String, TranscriptMessage)> {
    Some(match update {
        PaneUpdateEvent::V0(value) => {
            let kind = if value.kind == AgentMessageUpdateKind::SystemMessage {
                (TranscriptRole::System, TranscriptKind::System)
            } else {
                (ASSISTANT, TranscriptKind::Message)
            };
            let mut built = base(
                value.local_id,
                value.generation,
                value.seq,
                kind,
                value.text,
                value.complete,
            );
            built.subagent_id = value.subagent_id;
            (value.pane_id, built)
        }
        PaneUpdateEvent::V1(value) => {
            let mut built = base(
                value.local_id,
                value.generation,
                value.seq,
                (ASSISTANT, TranscriptKind::Thought),
                value.text,
                value.complete,
            );
            built.subagent_id = value.subagent_id;
            (value.pane_id, built)
        }
        PaneUpdateEvent::V2(value) => tool_event!(value),
        PaneUpdateEvent::V3(value) => tool_event!(value),
        PaneUpdateEvent::V4(value) => {
            let mut built = base(
                value.local_id,
                value.generation,
                value.seq,
                (ASSISTANT, TranscriptKind::Plan),
                String::new(),
                true,
            );
            built.plan = Some(value.entries);
            built.subagent_id = value.subagent_id;
            (value.pane_id, built)
        }
        PaneUpdateEvent::V5(value) => {
            let mut built = base(
                value.local_id,
                value.generation,
                value.seq,
                (ASSISTANT, TranscriptKind::Usage),
                String::new(),
                true,
            );
            built.usage = Some(value.usage);
            (value.pane_id, built)
        }
        PaneUpdateEvent::V7(value) => {
            // The line is the engine's. Without it (an older engine) the transcript brings it.
            let built = base(
                value.local_id,
                value.generation,
                value.seq,
                (TranscriptRole::System, TranscriptKind::System),
                value.text?,
                true,
            );
            (value.pane_id, built)
        }
        PaneUpdateEvent::V6(_) | PaneUpdateEvent::V8(_) => return None,
    })
}

/// A tool call as a transcript message, with the pane it belongs to; it is complete when the call
/// is over.
fn tool_entry(
    pane_id: String,
    local_id: String,
    generation: u32,
    seq: String,
    tool: ToolCall,
    subagent_id: Option<String>,
) -> (String, TranscriptMessage) {
    let mut built = base(
        local_id,
        generation,
        seq,
        (ASSISTANT, TranscriptKind::Tool),
        String::new(),
        tool.status.is_finished(),
    );
    built.tool = Some(tool);
    built.subagent_id = subagent_id;
    (pane_id, built)
}

/// One of the harness's own selectable options as a composer menu.
#[derive(Debug, Clone, PartialEq)]
pub struct Menu {
    pub config_id: String,
    pub title: String,
    pub choices: Vec<(String, String)>,
    /// The values of the choices the harness marks as approving every action without asking.
    pub full_access: Vec<String>,
    pub current: Option<String>,
}

impl Menu {
    fn new(option: &ConfigOption) -> Option<Self> {
        if option.options.is_empty() {
            return None;
        }
        let ConfigValue::V0(current) = &option.current_value else {
            return None;
        };
        Some(Self {
            config_id: option.id.clone(),
            title: option.name.clone(),
            choices: option
                .options
                .iter()
                .map(|choice| (choice.value.clone(), choice.name.clone()))
                .collect(),
            full_access: option
                .options
                .iter()
                .filter(|choice| {
                    choice.kind.as_deref()
                        == Some(soyeht_protocol::client_policy::PERMISSION_FULL_ACCESS_KIND)
                })
                .map(|choice| choice.value.clone())
                .collect(),
            current: Some(current.clone()),
        })
    }

    /// The name on the chip: the current choice, else the option's own title.
    pub fn label(&self) -> &str {
        self.current
            .as_ref()
            .and_then(|current| {
                self.choices
                    .iter()
                    .find(|(value, _)| value == current)
                    .map(|(_, name)| name.as_str())
            })
            .unwrap_or(&self.title)
    }
}

/// What the send button does right now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Send { enabled: bool },
    Stop { enabled: bool },
}

/// A model as its chip names it: without the provider that lists it ("OpenCode/Big Pickle" is "Big
/// Pickle"). Only a first part that is one word, up to a slash with something after it, is a
/// provider (`contracts/vectors/pane-header.json`, `modelLabel`).
pub fn model_label(name: &str) -> &str {
    match name.split_once('/') {
        Some((provider, model))
            if !provider.is_empty()
                && !provider.contains(char::is_whitespace)
                && !model.trim().is_empty() =>
        {
            model.trim()
        }
        _ => name,
    }
}

/// The composer's control row, built from the pane's session: harness, model, effort,
/// permission mode, the context ring, and the send button.
#[derive(Debug, Clone, PartialEq)]
pub struct Controls {
    pub harness: String,
    pub model: Option<Menu>,
    pub effort: Option<Menu>,
    pub permission: Option<Menu>,
    pub placeholder: String,
    pub action: Action,
    pub context: Option<f64>,
}

impl Controls {
    /// `harness_name` is the display name of the pane's harness, when the catalogue has it.
    pub fn new(
        pane: &Pane,
        context: Option<f64>,
        harness_name: Option<&str>,
        has_draft: bool,
        connected: bool,
    ) -> Option<Self> {
        let agent = pane.agent.as_ref()?;
        let find = |wanted: &dyn Fn(&ConfigOption) -> bool| {
            agent.options.iter().find(|option| wanted(option))
        };
        let running = pane.state.is_turn_running();
        let harness = harness_name.unwrap_or(&agent.harness).to_owned();
        Some(Self {
            model: find(&ConfigOption::is_model).and_then(Menu::new),
            effort: find(&ConfigOption::is_effort).and_then(Menu::new),
            permission: find(&ConfigOption::is_permission_mode).and_then(Menu::new),
            placeholder: if running {
                format!("Queue a message for {harness}\u{2026}")
            } else {
                format!("Message {harness}\u{2026}")
            },
            action: if running {
                Action::Stop {
                    enabled: pane.state != PaneState::Cancelling && connected,
                }
            } else {
                Action::Send {
                    enabled: has_draft && connected,
                }
            },
            context,
            harness,
        })
    }

    /// The controls while the engine switches the pane's agent: it takes no message until the
    /// switch ends, so the composer keeps what is typed and says why.
    pub fn during_switch(mut self, status: Option<&switch::Status>) -> Self {
        if let Some(status) = status.filter(|status| status.kind == switch::StatusKind::Starting) {
            self.placeholder.clone_from(&status.title);
            self.action = Action::Send { enabled: false };
        }
        self
    }

    /// The percentage the context ring's label shows.
    pub fn context_label(&self) -> String {
        self.context.map_or_else(
            || "\u{2013}".to_owned(),
            |fraction| format!("{}%", (fraction * 100.0).round()),
        )
    }
}

/// The status word at the header's trailing edge.
pub fn status_word(
    state: &PaneState,
    needs_authentication: bool,
    has_session: bool,
    switching: bool,
) -> String {
    // The engine is restarting the pane on another agent: it is starting, not ready, whatever the
    // agent it leaves says.
    if switching {
        return PaneState::Starting.as_str().to_owned();
    }
    if needs_authentication {
        return "Sign in".into();
    }
    if *state == PaneState::Starting && has_session {
        return "ready".into();
    }
    state.as_str().replace('_', " ")
}

pub mod action;
pub mod disclosure;
mod held;
pub mod window;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod vector_tests;
