//! What the carrier learns of one end of a move, whether an event told it or `move.status` did.

use soyeht_protocol::{
    MoveContinuation, MoveInfo, MoveManifest, MoveRefusal, MoveState, MoveUpdatedEvent, MoveWarning,
};

/// One end of a move at a moment.
#[derive(Debug, Clone, Default)]
pub(crate) struct Seen {
    pub state: Option<MoveState>,
    pub reason: Option<String>,
    pub manifest: Option<MoveManifest>,
    pub warnings: Vec<MoveWarning>,
    pub continuation: Option<MoveContinuation>,
    pub commit_seq: Option<String>,
    pub pane_id: Option<String>,
    pub workspace_id: Option<String>,
    pub branch: Option<String>,
    /// True when read from `move.status` (the engine's current state), false from a pushed event.
    pub from_status: bool,
}

impl From<MoveUpdatedEvent> for Seen {
    fn from(update: MoveUpdatedEvent) -> Self {
        Self {
            state: Some(update.state),
            reason: update.reason,
            manifest: update.manifest,
            warnings: update.warnings.unwrap_or_default(),
            continuation: update.continuation,
            commit_seq: update.commit_seq,
            pane_id: update.pane_id,
            workspace_id: update.workspace_id,
            branch: update.branch,
            from_status: false,
        }
    }
}

impl From<MoveInfo> for Seen {
    fn from(info: MoveInfo) -> Self {
        Self {
            state: Some(info.state),
            reason: info.reason,
            manifest: info.manifest,
            continuation: info.continuation,
            commit_seq: info.commit_seq,
            pane_id: info.pane_id,
            workspace_id: info.workspace_id,
            branch: info.branch,
            from_status: true,
            ..Self::default()
        }
    }
}

impl Seen {
    /// The reason an engine gave for a release or a return to `prepared`, when it is one of the
    /// refusals of the contract.
    pub fn refusal(&self) -> Option<MoveRefusal> {
        let reason = self.reason.as_deref()?;
        serde_json::from_value(serde_json::Value::String(reason.to_owned())).ok()
    }
}
