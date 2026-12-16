//! What the window keeps of how the panes lie on the stage: the sideways scrolls, the tab and
//! the pane to bring into view, the signature the panes' widths depend on, and the pointer's
//! drag of a divider or a pane.

use crate::layout_edit::Gestures;
use gpui::ScrollHandle;
use soyeht_client::avatar_settings::face_file;
use std::{cell::RefCell, collections::HashMap, path::PathBuf};

pub(crate) struct Stage {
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
    /// Where this device keeps the faces of its avatars, for the workspace tabs.
    pub(crate) faces_folder: Option<PathBuf>,
    /// The file each avatar's face is in, or none when this device has no picture of it: found
    /// once, so that a frame does not look on the disk, and found again when the library changes
    /// (`forget_faces`).
    face_files: RefCell<HashMap<String, Option<PathBuf>>>,
}

impl Stage {
    pub(crate) fn new() -> Self {
        Self {
            scroll: ScrollHandle::new(),
            tab_scroll: ScrollHandle::new(),
            board_scroll: ScrollHandle::new(),
            revealed_tab: None,
            hidden_tabs: 0,
            reveal: None,
            layout_signature: 0,
            gestures: Gestures::default(),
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
