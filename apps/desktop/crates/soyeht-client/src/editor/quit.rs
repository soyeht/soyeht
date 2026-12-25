//! What a quit of the app does with the open files (`quit_rule`).

use super::{EditorFile, Editors};
use crate::{Effect, quit_rule::UnsentFile};

impl Editors {
    /// The files whose last changes only this app has.
    pub fn unsent(&self) -> Vec<UnsentFile> {
        self.files.values().filter_map(EditorFile::unsent).collect()
    }

    /// Sends what waits for a quit; [`Editors::end_quit`] ends what this starts.
    pub fn send_for_quit(&mut self) -> Vec<Effect> {
        self.files
            .values_mut()
            .flat_map(EditorFile::send_for_quit)
            .collect()
    }

    pub fn end_quit(&mut self) {
        self.files.values_mut().for_each(EditorFile::end_quit);
    }
}
