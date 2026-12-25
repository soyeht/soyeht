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
}
