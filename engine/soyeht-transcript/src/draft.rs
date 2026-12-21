//! What a [`Decoder`] says of one line of a harness's record.

use serde_json::Value;
use soyeht_protocol::{PermissionOptionKind, TurnStopReason};

/// One answer a person may give to a question the harness waits on: the text to type into the pane
/// to give it, and how to call it.
#[derive(Debug, Clone, PartialEq)]
pub struct PermissionChoice {
    /// What the client types (`pane.input`) to choose this answer.
    pub keys: String,
    pub label: String,
    pub kind: PermissionOptionKind,
}

/// A change to the view a line of the record makes. `id` is the harness's own id of the record,
/// the same on every read; an id the view already holds replaces that item (the line was written
/// again).
#[derive(Debug, Clone, PartialEq)]
pub enum Draft {
    User {
        id: String,
        at: Option<String>,
        text: String,
    },
    Assistant {
        id: String,
        at: Option<String>,
        text: String,
    },
    /// A tool call. `id` is the id the call's result names.
    Tool {
        id: String,
        at: Option<String>,
        name: String,
        summary: String,
    },
    /// The end of the tool call `call_id`: it succeeded, or `failed`. It also ends a question about
    /// that call.
    ToolResult { call_id: String, failed: bool },
    /// The harness waits for the person to allow the call `call_id`. Only a harness whose record
    /// carries the question says this; for one whose record does not, the question comes from its
    /// hook (contract 28, section 3).
    Permission {
        id: String,
        at: Option<String>,
        call_id: String,
        name: String,
        summary: String,
        /// The line that says what the tool does was cut before it reached the view: the question
        /// offers no answer.
        truncated: bool,
        choices: Vec<PermissionChoice>,
    },
    /// The conversation was rewound: every item after the one with id `after` is gone (`None`: all
    /// of them). An `after` the view does not hold (it is older than the window) leaves nothing, and
    /// the view says it has earlier history. A harness that rewinds or rewrites its record to a
    /// shorter conversation says this, so the view keeps no stale item; the clients are told by
    /// `reset` and take the page whole.
    Truncate { after: Option<String> },
    TurnEnd {
        id: String,
        at: Option<String>,
        reason: TurnStopReason,
    },
}

impl Draft {
    /// The id of the view item this draft makes or changes; none for a draft that only ends a
    /// call or rewinds.
    pub fn item_id(&self) -> Option<&str> {
        match self {
            Self::User { id, .. }
            | Self::Assistant { id, .. }
            | Self::Tool { id, .. }
            | Self::Permission { id, .. }
            | Self::TurnEnd { id, .. } => Some(id),
            Self::ToolResult { .. } | Self::Truncate { .. } => None,
        }
    }
}

/// Reads the lines of one harness's record, in order. It may keep what it needs between lines (a
/// call it has seen and not seen end), and a new one starts when the view starts again.
pub trait Decoder: Send {
    /// Decodes one record. `offset` is the byte offset of its line in the file: a stable id for a
    /// record that carries none. It pushes what the record shows to `out`, and returns whether it
    /// knows this kind of record (a record it knows and has nothing to show for, such as a token
    /// count, is known). A record it does not know is counted by the caller, nothing more.
    fn record(&mut self, offset: u64, record: &Value, out: &mut Vec<Draft>) -> bool;
}
