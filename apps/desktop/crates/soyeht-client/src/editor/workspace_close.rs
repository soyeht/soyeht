//! Closing a workspace closes every document in it, so what was typed there reaches the engine
//! first, as it does for one pane (`EditorFile::close`).

use super::{EditorFile, Editors};
use crate::{Command, Effect};

impl Editors {
    /// Closes the workspace now, or once the edits of its documents have reached the engine.
    /// Edits the engine refused hold it open for as long as they are there.
    pub fn close_workspace(&mut self, workspace_id: &str) -> Vec<Effect> {
        if self
            .files
            .values()
            .any(|file| file.doc.workspace_id == workspace_id && file.paused().is_some())
        {
            return Vec::new();
        }
        if self.is_settling(workspace_id) {
            self.closing.insert(workspace_id.to_owned());
            return Vec::new();
        }
        vec![close(workspace_id)]
    }

    /// The workspaces that were waiting for their edits and have none left to wait for now.
    pub fn settled_workspace_closes(&mut self) -> Vec<Effect> {
        let ready: Vec<String> = self
            .closing
            .iter()
            .filter(|workspace_id| !self.is_settling(workspace_id))
            .cloned()
            .collect();
        ready
            .iter()
            .map(|workspace_id| {
                self.closing.remove(workspace_id);
                close(workspace_id)
            })
            .collect()
    }

    /// Whether the engine lacks text typed in the workspace's preview tab. A tab that is not
    /// known to be permanent counts as the preview.
    pub(crate) fn lacks_text_of_preview(&self, workspace_id: &str) -> bool {
        let permanent = |file: &EditorFile| {
            self.tabs
                .get(workspace_id)
                .into_iter()
                .flatten()
                .filter(|tab| tab.pane_id == file.doc.pane_id)
                .any(|tab| {
                    !tab.preview
                        || tab.preview_revision.as_deref() != Some(file.doc.revision.as_str())
                })
        };
        self.files.values().any(|file| {
            file.doc.workspace_id == workspace_id && file.is_settling() && !permanent(file)
        })
    }

    fn is_settling(&self, workspace_id: &str) -> bool {
        self.files
            .values()
            .any(|file| file.doc.workspace_id == workspace_id && file.is_settling())
    }
}

fn close(workspace_id: &str) -> Effect {
    Effect::Send(Command::CloseWorkspace {
        workspace_id: workspace_id.to_owned(),
    })
}
