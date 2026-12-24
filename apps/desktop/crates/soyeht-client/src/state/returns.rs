//! Where the person was in each workspace in this run of the app: coming back to it focuses the
//! pane they left there. Memory only, one entry per workspace, and an entry goes with its
//! workspace or pane. The Mac and iOS keep the same rule
//! (`contracts/vectors/workspace-return.json`).

use super::{Effect, State, workspaces};
use soyeht_protocol::Workspace;

impl State {
    /// Keeps the focused pane as the one left in its workspace.
    pub(super) fn remember_focus(&mut self) {
        if let Some((workspace_id, pane_id)) = self
            .focused_pane()
            .map(|pane| (pane.workspace_id.clone(), pane.pane_id.clone()))
        {
            self.left_panes.insert(workspace_id, pane_id);
        }
    }

    /// The focus an engine answer asks for: the pane it names, while the window is still on the
    /// workspace the request was made from. A person who has gone elsewhere is not pulled back:
    /// the pane is only kept as the one to return to in its workspace.
    pub(crate) fn focus_answered(
        &mut self,
        pane_id: &str,
        asked_from: Option<&str>,
    ) -> Option<Effect> {
        if asked_from.is_none() || self.selected_workspace.as_deref() == asked_from {
            return Some(Effect::FocusPane(pane_id.to_owned()));
        }
        if let Some(workspace_id) = self.pane(pane_id).map(|pane| pane.workspace_id.clone()) {
            self.left_panes.insert(workspace_id, pane_id.to_owned());
        }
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
