//! What the engine tells of files, tabs and the project tree on its own, and what it changes in the
//! editors.

use super::{Editors, at_least};
use crate::Effect;
use serde_json::Value;
use soyeht_protocol::{
    EditorTabsUpdatedEvent, EventName, FileChangedOnDiskEvent, FileConflictEvent,
    FileSaveFailedEvent, FileSavedEvent, Pane, ProjectEntryRenamedEvent, ProjectTreeChangedEvent,
};

impl Editors {
    /// Whether a notification of the engine is about files, tabs or the project tree.
    pub fn handles(name: &EventName) -> bool {
        matches!(
            name,
            EventName::FileChangedOnDisk
                | EventName::FileSaved
                | EventName::FileConflict
                | EventName::FileSaveFailed
                | EventName::EditorTabsUpdated
                | EventName::ProjectTreeChanged
                | EventName::ProjectEntryRenamed
        )
    }

    /// What a notification of the engine about files, tabs or the project tree changes.
    pub fn notification(
        &mut self,
        name: &EventName,
        params: Value,
        panes: &[Pane],
    ) -> serde_json::Result<Vec<Effect>> {
        let mut effects = self.noted(name, params, panes)?;
        effects.extend(self.conflicted_closes());
        Ok(self.pinned(effects))
    }

    fn noted(
        &mut self,
        name: &EventName,
        params: Value,
        panes: &[Pane],
    ) -> serde_json::Result<Vec<Effect>> {
        Ok(match name {
            EventName::FileChangedOnDisk => {
                let event: FileChangedOnDiskEvent = serde_json::from_value(params)?;
                match self.files.get_mut(&event.file_id) {
                    // What the engine says of an older disk text is not what this file is at.
                    Some(file) if !at_least(&event.disk_revision, &file.doc.disk_revision) => {
                        Vec::new()
                    }
                    Some(file) => {
                        // With no line changed on the same version of the disk, a conflict
                        // ended with the draft kept: the marks on screen are still true.
                        if event.disk_revision != file.doc.disk_revision
                            || !event.changed_lines.is_empty()
                        {
                            file.changed_lines = event.changed_lines;
                        }
                        file.conflict_ended(event.disk_revision)
                    }
                    None => Vec::new(),
                }
            }
            EventName::FileSaved => {
                let event: FileSavedEvent = serde_json::from_value(params)?;
                match self.files.get_mut(&event.file.file_id) {
                    Some(file) => {
                        file.saved_by = Some(event.by);
                        file.save_status.saved();
                        file.changed_lines.clear();
                        file.changed_elsewhere(event.file)
                    }
                    None => Vec::new(),
                }
            }
            EventName::FileConflict => {
                let event: FileConflictEvent = serde_json::from_value(params)?;
                if let Some(file) = self.files.get_mut(&event.file_id)
                    && at_least(&event.draft_revision, &file.doc.revision)
                    && at_least(&event.disk_revision, &file.doc.disk_revision)
                    && (!at_least(&file.doc.revision, &event.draft_revision)
                        || !at_least(&file.doc.disk_revision, &event.disk_revision))
                {
                    file.doc.revision = event.draft_revision;
                    file.doc.disk_revision = event.disk_revision;
                    file.doc.conflicted = true;
                }
                Vec::new()
            }
            EventName::FileSaveFailed => {
                let event: FileSaveFailedEvent = serde_json::from_value(params)?;
                if let Some(file) = self.files.get_mut(&event.file_id) {
                    file.save_status.told(event.reason);
                }
                Vec::new()
            }
            EventName::EditorTabsUpdated => {
                let event: EditorTabsUpdatedEvent = serde_json::from_value(params)?;
                self.attempts.next_tabs(&event.workspace_id);
                self.set_tabs(event.workspace_id, event.tabs, panes)
            }
            EventName::ProjectTreeChanged => {
                let event: ProjectTreeChangedEvent = serde_json::from_value(params)?;
                self.trees.changed(&event.workspace_id, &event.paths)
            }
            EventName::ProjectEntryRenamed => {
                let event: ProjectEntryRenamedEvent = serde_json::from_value(params)?;
                for doc in event.files {
                    if let Some(file) = self.files.get_mut(&doc.file_id) {
                        file.adopt_doc(doc);
                    }
                }
                Vec::new()
            }
            _ => Vec::new(),
        })
    }
}
