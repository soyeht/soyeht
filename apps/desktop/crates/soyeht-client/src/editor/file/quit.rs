//! What a quit of the app does with one file (`quit_rule`).

use super::EditorFile;
use crate::{Effect, quit_rule::UnsentFile};

impl EditorFile {
    /// Its changes that only this app has, when it has some.
    pub(in crate::editor) fn unsent(&self) -> Option<UnsentFile> {
        self.is_settling().then(|| {
            let refusal = self.refusal_reason().or(self.kept.as_deref());
            UnsentFile {
                path: self.doc.path.clone(),
                may_arrive: !self.offline && refusal.is_none() && !self.waits_for_choice(),
                refusal: refusal.map(str::to_owned),
            }
        })
    }

    /// A quit is being decided: what may still arrive is sent now, and what the engine refuses
    /// meanwhile is kept, in a writing document too. What it had refused is not sent again.
    pub(in crate::editor) fn send_for_quit(&mut self) -> Vec<Effect> {
        self.quitting = true;
        if self.unsent().is_some_and(|file| file.may_arrive) {
            self.send_now()
        } else {
            Vec::new()
        }
    }

    pub(in crate::editor) fn end_quit(&mut self) {
        self.quitting = false;
    }
}
