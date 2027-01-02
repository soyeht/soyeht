//! What the window keeps of how the panes lie on the stage: the sideways scrolls, the tab and
//! the pane to bring into view, the signature the panes' widths depend on, and the pointer's
//! drag of a divider or a pane.

use crate::layout_edit::Gestures;
use crate::terminal_view::CellSize;
use gpui::ScrollHandle;
use soyeht_client::avatar_settings::face_file;
use soyeht_client::pane_zoom::PaneZoom;
use std::{cell::RefCell, collections::HashMap, path::PathBuf};

/// What the panes are laid out in, as the last frame measured it: kept while the window shows no
/// pane too, so that the first terminal of a workspace starts at the size it will have.
#[derive(Clone, Copy)]
pub(crate) struct Room {
    /// The width and height the panes share, without the halo around them.
    pub(crate) size: (f64, f64),
    pub(crate) cell: CellSize,
}

pub(crate) struct Stage {
    /// None until a frame was drawn.
    pub(crate) room: Option<Room>,
    /// The sideways scroll of the stage, when the panes need more room than the window has.
    pub(crate) scroll: ScrollHandle,
    /// The sideways scroll of the workspace tabs.
    pub(crate) tab_scroll: ScrollHandle,
    /// The scroll of the tasks board, which has a column for each state.
    pub(crate) board_scroll: ScrollHandle,
    /// How far the list of the tasks is scrolled.
    pub(crate) list_scroll: ScrollHandle,
    /// The workspace whose tab was last scrolled into view.
    pub(crate) revealed_tab: Option<String>,
    /// How many tabs were not wholly in view when the last frame was laid out.
    pub(crate) hidden_tabs: usize,
    /// The pane to bring into view on the next frame, once the stage has been laid out.
    pub(crate) reveal: Option<String>,
    /// What decides how wide the panes are besides the size of their own card: the window, the
    /// rail and the workspace's arrangement.
    pub(crate) layout_signature: u64,
    /// The divider or the pane being dragged.
    pub(crate) gestures: Gestures,
    /// The zoom of the panes (ADR 0184): the focused pane alone, the others running undrawn.
    pub(crate) zoom: PaneZoom,
    /// The workspace the zoom was turned on in; another one ends it.
    pub(crate) zoom_workspace: Option<String>,
    /// Where this device keeps the faces of its avatars, for the workspace tabs.
    pub(crate) faces_folder: Option<PathBuf>,
    /// The file each avatar's face is in, or none when this device has no picture of it: found
    /// once, so that a frame does not look on the disk, and found again when the library changes
    /// (`forget_faces`).
    face_files: RefCell<HashMap<String, Option<PathBuf>>>,
}

impl Stage {
    /// Ends the zoom when it no longer applies: outside the agents' place (`editable` is false
    /// there) and in a workspace other than the one it was turned on in. Called every frame,
    /// whatever the place draws, so that leaving the grid and coming back finds the panes again.
    pub(crate) fn settle_zoom(&mut self, editable: bool, workspace: Option<&str>) {
        if self.zoom.is_zoomed() && (!editable || self.zoom_workspace.as_deref() != workspace) {
            self.zoom.leave();
        }
    }

    pub(crate) fn new() -> Self {
        Self {
            room: None,
            scroll: ScrollHandle::new(),
            tab_scroll: ScrollHandle::new(),
            board_scroll: ScrollHandle::new(),
            list_scroll: ScrollHandle::new(),
            revealed_tab: None,
            hidden_tabs: 0,
            reveal: None,
            layout_signature: 0,
            gestures: Gestures::default(),
            zoom: PaneZoom::default(),
            zoom_workspace: None,
            faces_folder: crate::avatar_settings_ui::faces_folder(),
            face_files: RefCell::default(),
        }
    }

    /// The picture of an avatar's face this device keeps, if it keeps one.
    pub(crate) fn face_of(&self, avatar_id: &str) -> Option<PathBuf> {
        let folder = self.faces_folder.as_deref()?;
        self.face_files
            .borrow_mut()
            .entry(avatar_id.to_owned())
            .or_insert_with(|| face_file(folder, avatar_id).filter(|file| file.is_file()))
            .clone()
    }

    /// The library of avatars has changed: a picture may have come or gone.
    pub(crate) fn forget_faces(&self) {
        self.face_files.borrow_mut().clear();
    }

    /// The indices of tabs clipped past `tab_scroll`'s viewport, and the chevron targets
    /// `(left, right)` for moving to the next hidden tab on each side.
    pub(crate) fn tab_overflow(
        &self,
        count: usize,
    ) -> (Vec<usize>, (Option<usize>, Option<usize>)) {
        let viewport = self.tab_scroll.bounds();
        let view = (f32::from(viewport.left()), f32::from(viewport.right()));
        let edges: Vec<Option<(f32, f32)>> = (0..count)
            .map(|index| {
                self.tab_scroll
                    .bounds_for_item(index)
                    .map(|tab| (f32::from(tab.left()), f32::from(tab.right())))
            })
            .collect();
        let hidden = edges
            .iter()
            .enumerate()
            .filter_map(|(index, edges)| {
                let (left, right) = (*edges)?;
                (view.1 > view.0 && (left < view.0 || right > view.1)).then_some(index)
            })
            .collect();
        (hidden, tab_scroll_targets(&edges, view))
    }
}

/// The next tab hidden past each end of `viewport` (`(left, right)`), from each tab's `(left,
/// right)` edges in order: `<` moves to the rightmost tab clipped on the left, and `>` to the
/// leftmost clipped on the right.
pub(crate) fn tab_scroll_targets(
    tabs: &[Option<(f32, f32)>],
    viewport: (f32, f32),
) -> (Option<usize>, Option<usize>) {
    let (view_left, view_right) = viewport;
    if view_right <= view_left {
        return (None, None);
    }
    let left = tabs
        .iter()
        .enumerate()
        .rfind(|(_, edges)| edges.is_some_and(|(left, _)| left < view_left))
        .map(|(index, _)| index);
    let right = tabs
        .iter()
        .enumerate()
        .find(|(_, edges)| edges.is_some_and(|(_, right)| right > view_right))
        .map(|(index, _)| index);
    (left, right)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn zoomed_in(workspace: &str) -> Stage {
        let mut stage = Stage::new();
        stage.zoom.toggle(Some("a"));
        stage.zoom_workspace = Some(workspace.to_owned());
        stage
    }

    #[test]
    fn the_zoom_ends_when_the_place_or_the_workspace_changes() {
        let mut stage = zoomed_in("w");
        stage.settle_zoom(true, Some("w"));
        assert!(
            stage.zoom.is_zoomed(),
            "the agents' place, the same workspace"
        );
        stage.settle_zoom(false, Some("w"));
        assert!(
            !stage.zoom.is_zoomed(),
            "another place ends it, drawn or not"
        );
        stage.settle_zoom(true, Some("w"));
        assert!(
            !stage.zoom.is_zoomed(),
            "and it does not come back with the place"
        );

        let mut stage = zoomed_in("w");
        stage.settle_zoom(true, Some("other"));
        assert!(!stage.zoom.is_zoomed(), "another workspace");
        let mut stage = zoomed_in("w");
        stage.settle_zoom(true, None);
        assert!(!stage.zoom.is_zoomed(), "no workspace");
    }

    #[test]
    fn tab_scroll_targets_pick_the_next_hidden_tab_on_each_side() {
        let tabs: Vec<Option<(f32, f32)>> = (0..10)
            .map(|i| Some((i as f32 * 100.0, (i + 1) as f32 * 100.0)))
            .collect();
        // Left end: tabs 0..4 visible, 4..10 hidden right.
        assert_eq!(tab_scroll_targets(&tabs, (0.0, 400.0)), (None, Some(4)));
        // Right end: tabs 0..6 hidden left, 6..10 visible.
        assert_eq!(tab_scroll_targets(&tabs, (600.0, 1000.0)), (Some(5), None));
        // Middle: 0..3 hidden left, 3..6 visible, 6..10 hidden right.
        assert_eq!(
            tab_scroll_targets(&tabs, (300.0, 600.0)),
            (Some(2), Some(6))
        );
        assert_eq!(tab_scroll_targets(&tabs, (0.0, 1000.0)), (None, None));
        assert_eq!(tab_scroll_targets(&tabs, (0.0, 0.0)), (None, None));
    }
}
