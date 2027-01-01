//! An arrangement the person is dragging toward: shown in place of the stored one while a
//! divider moves, and stored once it lets go (the Mac's layout draft: `beginDraft`,
//! `updateDraft`, `commitDraft`).

use super::{Effect, State};
use crate::layout::{self, Refused, Zone};
use soyeht_protocol::{Workspace, WorkspacePaneLayoutNode as Node};

/// What the person is told when the engine does not store an arrangement; the Mac's words.
const NOT_SAVED: &str = "Couldn't save the layout. The last saved arrangement is back.";

/// The tree a workspace is being dragged to.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct LayoutDraft {
    pub(crate) workspace_id: String,
    pub(crate) tree: Node,
}

impl State {
    /// Shows `tree` for `workspace_id` until the draft is stored or dropped.
    pub fn draft_layout(&mut self, workspace_id: &str, tree: Node) {
        self.layout_draft = Some(LayoutDraft {
            workspace_id: workspace_id.to_owned(),
            tree,
        });
    }

    /// Drops the draft: the stored arrangement shows again.
    pub fn cancel_layout_draft(&mut self) {
        self.layout_draft = None;
    }

    /// Whether `workspace_id` currently has an active layout draft.
    pub fn has_layout_draft(&self, workspace_id: &str) -> bool {
        self.layout_draft
            .as_ref()
            .is_some_and(|draft| draft.workspace_id == workspace_id)
    }

    /// Stores the draft as the arrangement of its workspace, when the workspace still has the
    /// panes the draft arranges and the draft changes something. The change shows at once;
    /// the engine's echo of the stored layout comes a round trip later.
    pub fn commit_layout_draft(&mut self) -> Vec<Effect> {
        let Some(draft) = self.layout_draft.take() else {
            return Vec::new();
        };
        let current = self.layout(&draft.workspace_id, |_| true);
        if current.as_ref() == Some(&draft.tree)
            || current.is_none_or(|tree| !same_panes(&tree, &draft.tree))
        {
            return Vec::new();
        }
        vec![self.store_layout(&draft.workspace_id, draft.tree)]
    }

    /// Drops pane `pane_id` on `zone` of pane `target` and stores the arrangement that makes, as
    /// the Mac's drop does (`commitPaneDrop`). Both panes must be in the same workspace. The
    /// change shows at once; the arrangement goes back if the engine refuses it.
    pub fn move_pane(
        &mut self,
        pane_id: &str,
        target: &str,
        zone: Zone,
    ) -> Result<Vec<Effect>, Refused> {
        self.cancel_layout_draft();
        let workspace_id = self
            .pane(pane_id)
            .map(|pane| pane.workspace_id.clone())
            .filter(|id| {
                self.pane(target)
                    .is_some_and(|pane| &pane.workspace_id == id)
            })
            .ok_or(Refused::NoSuchPane)?;
        let tree = self
            .layout(&workspace_id, |_| true)
            .ok_or(Refused::NoSuchPane)?;
        let moved = layout::move_pane(&tree, pane_id, target, zone)?;
        self.draft_layout(&workspace_id, moved);
        Ok(self.commit_layout_draft())
    }

    /// Remembers the layout the engine sent for `workspace`.
    pub(crate) fn confirm_layout(&mut self, workspace: &Workspace) {
        self.confirmed_layouts
            .insert(workspace.workspace_id.clone(), workspace.layout.clone());
    }

    /// The engine stored or refused an arrangement of `workspace_id`. While a newer one is on its
    /// way the screen keeps that; the answer of the last one shows what the engine holds.
    pub(super) fn layout_answered(&mut self, workspace_id: &str, stored: bool) -> Vec<Effect> {
        if let Some(sent) = self.pending.layouts.get_mut(workspace_id) {
            *sent -= 1;
            if *sent > 0 {
                return Vec::new();
            }
            self.pending.layouts.remove(workspace_id);
        }
        if stored {
            self.draw_confirmed_layout(workspace_id);
        } else {
            self.restore_confirmed_layout(workspace_id);
        }
        Vec::new()
    }

    /// The engine refused the arrangement drawn for `workspace_id`: the last one it confirmed is
    /// drawn again, and the person is told (the Mac's `PaneLayoutController` drops what was
    /// queued and shows its confirmed state).
    pub(crate) fn restore_confirmed_layout(&mut self, workspace_id: &str) {
        // A divider held in another workspace is not part of the refusal.
        self.layout_draft
            .take_if(|draft| draft.workspace_id == workspace_id);
        self.draw_confirmed_layout(workspace_id);
        self.report(super::problem::kind::LAYOUT_NOT_SAVED, NOT_SAVED);
    }

    fn draw_confirmed_layout(&mut self, workspace_id: &str) {
        if let (Some(confirmed), Some(workspace)) = (
            self.confirmed_layouts.get(workspace_id),
            self.workspaces
                .iter_mut()
                .find(|workspace| workspace.workspace_id == workspace_id),
        ) {
            workspace.layout = confirmed.clone();
        }
    }
}

/// Whether two arrangements place the same panes.
pub(crate) fn same_panes(first: &Node, second: &Node) -> bool {
    let (mut first, mut second) = (layout::pane_ids(first), layout::pane_ids(second));
    first.sort_unstable();
    second.sort_unstable();
    first == second
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Event, testing};
    use serde_json::json;
    use soyeht_protocol::EventName;

    fn split(left: f64, right: f64) -> Node {
        serde_json::from_value(json!({
            "axis": "horizontal",
            "children": [
                {"weight": left, "node": {"paneId": "a", "kind": "terminal"}},
                {"weight": right, "node": {"paneId": "b", "kind": "terminal"}}
            ]
        }))
        .unwrap()
    }

    fn ws_layout_event(tree: &Node) -> Event {
        let mut ws = testing::workspace("w");
        ws.layout = json!({"version": 2, "mode": "custom", "tree": tree});
        testing::event(EventName::WorkspaceLayoutUpdated, json!({"workspace": ws}))
    }

    fn answered(stored: bool) -> Event {
        Event::LayoutAnswered {
            workspace_id: "w".into(),
            stored,
        }
    }

    #[test]
    fn restore_confirmed_layout_clears_only_that_workspaces_draft() {
        let mut state = testing::connected(&[("a", "terminal"), ("b", "terminal")]);
        let confirmed = split(1.0, 1.0);
        let edited = split(1.4, 0.6);
        let mut ws = testing::workspace("w");
        ws.layout = json!({"version": 2, "mode": "custom", "tree": confirmed});
        state.confirm_layout(&ws);
        state.draft_layout("w", edited.clone());
        assert!(state.has_layout_draft("w"));
        state.restore_confirmed_layout("w");
        assert!(!state.has_layout_draft("w"));
        assert_eq!(state.layout("w", |_| true), Some(confirmed));

        state.draft_layout("w2", edited);
        state.restore_confirmed_layout("w");
        assert!(state.has_layout_draft("w2"));
    }

    #[test]
    fn a_newer_arrangement_stays_while_an_older_one_is_answered() {
        let mut state = testing::connected(&[("a", "terminal"), ("b", "terminal")]);
        let arranged = |state: &State| state.layout("w", |_| true).unwrap();
        let commit = |state: &mut State, tree: &Node| {
            state.draft_layout("w", tree.clone());
            assert_eq!(state.commit_layout_draft().len(), 1);
        };
        let (first, second, theirs) = (split(1.2, 0.8), split(1.5, 0.5), split(0.5, 1.5));
        commit(&mut state, &first);
        commit(&mut state, &second);
        state.apply(ws_layout_event(&first));
        state.apply(answered(true));
        assert_eq!(arranged(&state), second);
        // The newer one is refused: the one that was stored comes back, and is said.
        state.apply(answered(false));
        assert_eq!(arranged(&state), first);
        assert_eq!(state.problem(), Some(NOT_SAVED));
        state.dismiss_problem();

        // A refusal of the older one says nothing, and leaves a divider that is held.
        commit(&mut state, &second);
        commit(&mut state, &theirs);
        state.draft_layout("w", split(1.8, 0.2));
        state.apply(answered(false));
        assert!(state.has_layout_draft("w"));
        assert_eq!(state.problem(), None);
        state.cancel_layout_draft();

        // Another window's arrangement, told meanwhile, shows once nothing is on its way.
        state.apply(ws_layout_event(&second));
        assert_eq!(arranged(&state), theirs);
        state.apply(answered(true));
        assert_eq!(arranged(&state), second);
        state.apply(ws_layout_event(&first));
        assert_eq!(arranged(&state), first);
    }
}
