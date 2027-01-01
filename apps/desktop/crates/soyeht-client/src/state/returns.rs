//! Where the person was in each workspace in this run of the app: coming back to it focuses the
//! pane they left there. Memory only, one entry per workspace, and an entry goes with its
//! workspace or pane. The Mac and iOS keep the same rule
//! (`contracts/vectors/workspace-return.json`).

use super::{Effect, State, workspaces};
use soyeht_protocol::{Pane, Workspace};
use std::collections::{HashMap, HashSet};

/// What is on its way to the engine and how many times the person has moved.
#[derive(Default)]
pub(crate) struct Pending {
    /// How many times the person went to another workspace, pane or destination.
    pub(crate) moves: u64,
    /// Value of `moves` when each workspace being made was asked for, by request.
    pub(crate) asked_at: HashMap<u64, u64>,
    /// Value of `moves` when the latest `editor.open` or `writing.open` was sent.
    pub(crate) document_open: Option<u64>,
    /// Ids of panes and workspaces whose close has been sent and not yet answered.
    pub(crate) closing: HashSet<String>,
    /// How many arrangements of each workspace were sent and are not answered yet.
    pub(crate) layouts: HashMap<String, usize>,
    /// Why the last load of a task's detail failed, until it is asked for again or arrives.
    pub(crate) task_load_failures: HashMap<(String, String), String>,
}

impl State {
    /// Records that the person moved to another workspace, pane or destination: opens already in
    /// flight must not take the keyboard when they answer.
    pub fn person_moved(&mut self) {
        self.pending.moves = self.pending.moves.wrapping_add(1);
    }

    /// Remembers that request `ticket` asked for a new workspace.
    pub fn expect_workspace(&mut self, ticket: u64) {
        self.pending.asked_at.insert(ticket, self.pending.moves);
    }

    /// Records an in-flight `OpenWeb` request for `workspace_id`.
    pub fn expect_web_open(&mut self, ticket: u64, workspace_id: &str) {
        self.expect_open(ticket, workspace_id);
        if let Some(expected) = self.expected.last_mut() {
            expected.web = true;
        }
    }

    /// Whether a web pane is already being opened in `workspace_id`.
    pub fn web_open_pending(&self, workspace_id: &str) -> bool {
        self.expected
            .iter()
            .any(|expected| expected.web && expected.workspace_id == workspace_id)
    }

    /// Whether a close of pane or workspace `id` is in flight.
    pub fn is_closing(&self, id: &str) -> bool {
        self.pending.closing.contains(id)
    }

    /// Releases a pane or workspace close that could not be queued.
    pub fn clear_closing(&mut self, id: &str) {
        self.pending.closing.remove(id);
    }

    /// Releases all in-flight closes after a failure.
    pub(crate) fn clear_all_closing(&mut self) {
        self.pending.closing.clear();
    }

    /// Marks any pane or workspace whose close command is in `effects` as in flight.
    pub(crate) fn note_closing(&mut self, effects: &[Effect]) {
        for effect in effects {
            if let Effect::Send(
                crate::Command::ClosePane { pane_id: id }
                | crate::Command::CloseWorkspace { workspace_id: id },
            ) = effect
            {
                self.pending.closing.insert(id.clone());
            }
        }
    }

    pub(super) fn forget_pending(&mut self) {
        let moves = self.pending.moves;
        self.pending = Pending {
            moves,
            ..Pending::default()
        };
    }

    /// Keeps the focused pane as the one left in its workspace.
    pub(super) fn remember_focus(&mut self) {
        if let Some((workspace_id, pane_id)) = self
            .focused_pane()
            .map(|pane| (pane.workspace_id.clone(), pane.pane_id.clone()))
        {
            self.left_panes.insert(workspace_id, pane_id);
        }
    }

    /// As [`State::focus_answered`], for a document. Its answer does not say which request it
    /// is of, so one of another workspace than the one shown never comes in front.
    pub(super) fn focus_document(&mut self, pane: &Pane) -> Option<Effect> {
        let here = self.selected_workspace.as_deref() == Some(pane.workspace_id.as_str());
        let asked_at = self.pending.document_open.filter(|_| here);
        self.focus_answered(&pane.pane_id, asked_at)
    }

    /// The focus an engine answer asks for: the pane it names, while the person has not moved
    /// since the request was made (`asked_at`), or, when that is not known, while the window is
    /// on the pane's workspace. A person who has gone elsewhere is not pulled back: the pane is
    /// only kept as the one to return to in its workspace.
    pub(crate) fn focus_answered(
        &mut self,
        pane_id: &str,
        asked_at: Option<u64>,
    ) -> Option<Effect> {
        let workspace_id = self.pane(pane_id)?.workspace_id.clone();
        let stayed = match asked_at {
            Some(at) => at == self.pending.moves,
            None => Some(workspace_id.as_str()) == self.selected_workspace.as_deref(),
        };
        if stayed {
            return Some(Effect::FocusPane(pane_id.to_owned()));
        }
        self.left_panes.insert(workspace_id, pane_id.to_owned());
        None
    }

    /// The pane that going to `workspace_id` focuses: the one left there while that workspace
    /// still holds it, else its default.
    pub(super) fn pane_to_return_to(&self, workspace_id: &str) -> Option<String> {
        self.left_panes
            .get(workspace_id)
            .filter(|pane_id| {
                self.pane(pane_id)
                    .is_some_and(|pane| pane.workspace_id == workspace_id)
            })
            .cloned()
            .or_else(|| self.default_focus(workspace_id))
    }

    /// Where the window goes when the workspace it is on is not in `arriving`: its nearest
    /// survivor in the order it had, by the rule of a close.
    pub(super) fn neighbour_of_a_workspace_gone(&self, arriving: &[Workspace]) -> Option<String> {
        let gone = self.selected_workspace.as_deref()?;
        let listed = |id: &str| arriving.iter().any(|w| w.workspace_id == id);
        if listed(gone) {
            return None;
        }
        let order: Vec<String> = self
            .workspaces
            .iter()
            .map(|w| w.workspace_id.clone())
            .filter(|id| id == gone || listed(id))
            .collect();
        workspaces::selection_after_closing(&order, gone)
    }

    pub(super) fn forget_left_pane(&mut self, pane_id: &str) {
        self.left_panes.retain(|_, left| left != pane_id);
    }

    /// Drops what a snapshot no longer lists.
    pub(super) fn forget_unlisted_returns(&mut self) {
        let (workspaces, panes) = (&self.workspaces, &self.panes);
        self.left_panes.retain(|workspace_id, pane_id| {
            workspaces
                .iter()
                .any(|workspace| workspace.workspace_id == *workspace_id)
                && panes.iter().any(|pane| pane.pane_id == *pane_id)
        });
    }
}

#[cfg(test)]
mod tests;
