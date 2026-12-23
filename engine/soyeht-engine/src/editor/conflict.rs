//! The person's choice between the two texts of a conflict: `file.save` with `keep` (ADR 0047).
//!
//! The text that is not kept is in the file's local history before it is replaced, in the
//! transaction that stores the choice.

use super::persistence::{
    changed_lines, conflicting_versions, next_revision, outside_version, revision,
};
use crate::{
    core::Core,
    errors::{self, Result},
    model,
};
use serde_json::json;
use soyeht_protocol::{FileChangedOnDiskDraft, FileConflictChoice, FileSaveParams};
use soyeht_store::editor::EditorFile;

impl Core {
    /// Ends the conflict of the file the way `request` chooses. A request that chooses nothing
    /// leaves it. A choice names the disk version the person was shown, so one made before the
    /// disk changed again is refused and both texts stay.
    pub(super) fn resolve_editor_conflict(
        &mut self,
        connection: &str,
        request: &FileSaveParams,
    ) -> Result<()> {
        let Some(keep) = &request.keep else {
            return Ok(());
        };
        self.require_person(connection, "Only a person may choose between two texts")?;
        let shown = request.disk_revision.as_deref().ok_or_else(|| {
            errors::invalid("A choice between two texts names the disk version it was shown")
        })?;
        let file = self.editor.stored(&request.file_id)?.clone();
        if file.disk_revision != revision(shown)? {
            return Err(errors::stale_version("The file changed on disk again"));
        }
        match keep {
            FileConflictChoice::Draft => self.keep_draft(file),
            FileConflictChoice::Disk => self.keep_disk_text(file),
        }
    }

    /// The draft becomes a change of the text found on the disk, which the next save replaces.
    fn keep_draft(&mut self, mut file: EditorFile) -> Result<()> {
        let outside = outside_version(&file, self.timestamp());
        let Some(disk) = file.conflict_text.take() else {
            return Ok(());
        };
        let (file_id, shown) = (file.file_id.clone(), file.revision);
        file.disk_text = disk;
        file.revision = next_revision(shown)?;
        file.updated_ms = self.now_ms();
        let kept = file.revision;
        self.persist_editor_system(
            "keep-draft",
            file,
            outside.as_slice(),
            json!({}),
            Vec::new(),
            true,
        )?;
        self.editor.carry_edit_history(&file_id, shown, kept);
        Ok(())
    }

    /// The text found on the disk becomes the text of the file, and the draft ends. Nothing is
    /// written to the disk.
    fn keep_disk_text(&mut self, mut file: EditorFile) -> Result<()> {
        let versions = conflicting_versions(&mut file, &self.timestamp())?;
        let (Some(disk), Some(draft)) = (file.conflict_text.take(), file.draft_text.take()) else {
            return Ok(());
        };
        let event = model::pending(&FileChangedOnDiskDraft {
            file_id: file.file_id.clone(),
            disk_revision: file.disk_revision.to_string(),
            changed_lines: changed_lines(&draft, &disk),
        })?;
        file.disk_text = disk;
        file.draft_author = None;
        file.updated_ms = self.now_ms();
        self.persist_editor_system("keep-disk", file, &versions, json!({}), vec![event], false)
    }
}

#[cfg(test)]
mod tests {
    use super::super::{
        conflict_history_tests::{DRAFT, OUTSIDE, mine, outside},
        save_failure_tests::{Rig, TICK_MS},
    };
    use crate::errors::Error;
    use serde_json::{Value, json};
    use std::fs;

    impl Rig {
        /// `file.save` with the choice `keep`, made on the disk version `shown`.
        fn keep(&mut self, keep: &str, shown: &Value) -> crate::errors::Result<Value> {
            let mut params = json!({"fileId":self.file_id,"keep":keep});
            if !shown.is_null() {
                params["diskRevision"] = shown.clone();
            }
            self.fixture.try_call("file.save", params)
        }

        fn disk_revision(&mut self) -> Value {
            let file_id = self.file_id.clone();
            self.fixture.read(&file_id)["file"]["diskRevision"].clone()
        }

        fn text(&mut self) -> String {
            let file_id = self.file_id.clone();
            self.fixture.text(&file_id)
        }
    }

    #[tokio::test]
    async fn keeping_the_draft_saves_it_with_the_outside_text_in_history_and_undo_still_works() {
        let mut rig = Rig::in_conflict().await;
        let shown = rig.disk_revision();
        let answer = rig.keep("draft", &shown).unwrap();
        assert_eq!(answer["file"]["conflicted"], false);
        assert_eq!(rig.history(), [outside(OUTSIDE)]);
        assert_eq!(rig.on_disk(), OUTSIDE, "the history comes before the save");
        rig.tick_for(TICK_MS);
        assert_eq!(rig.on_disk(), DRAFT);
        assert_eq!(rig.history(), [mine(DRAFT), outside(OUTSIDE)]);

        // The same request again, as after a lost answer, finds nothing to choose.
        assert_eq!(rig.keep("draft", &shown).unwrap()["file"]["dirty"], false);
        rig.change("file.undo", "undo", json!({}));
        assert_eq!(rig.text(), "fn main() {}\n");
    }

    #[tokio::test]
    async fn keeping_the_disk_text_drops_the_draft_into_history_and_writes_nothing() {
        let mut rig = Rig::in_conflict().await;
        rig.fixture.notifications().await;
        let shown = rig.disk_revision();
        let answer = rig.keep("disk", &shown).unwrap();
        assert_eq!(answer["file"]["conflicted"], false);
        assert_eq!(answer["file"]["dirty"], false);
        assert_eq!(rig.text(), OUTSIDE);
        assert_eq!(rig.history(), [outside(OUTSIDE), mine(DRAFT)]);
        let told = rig.fixture.notifications().await;
        assert!(
            told.iter()
                .any(|frame| frame["method"] == "file.changed_on_disk"),
            "the other clients read the file again: {told:?}"
        );

        // A repeated request must not drop what was typed since.
        rig.type_text("z");
        rig.keep("disk", &shown).unwrap();
        rig.tick_for(2_000);
        assert_eq!(rig.on_disk(), format!("z{OUTSIDE}"));
    }

    #[tokio::test]
    async fn a_choice_made_before_the_disk_changed_again_is_refused_and_loses_nothing() {
        let mut rig = Rig::in_conflict().await;
        let shown = rig.disk_revision();
        fs::write(rig.path(), "another\n").unwrap();
        rig.tick_for(2_000);
        for keep in ["draft", "disk"] {
            let refused = rig.keep(keep, &shown);
            assert!(
                matches!(refused, Err(Error::StaleVersion(_))),
                "{refused:?}"
            );
        }
        let unnamed = rig.keep("draft", &Value::Null);
        assert!(
            matches!(unnamed, Err(Error::InvalidParams(_))),
            "{unnamed:?}"
        );
        rig.tick_for(61_000);
        assert!(rig.conflicted());
        assert_eq!(
            (rig.on_disk().as_str(), rig.text()),
            ("another\n", DRAFT.into())
        );
        assert_eq!(rig.history(), []);
    }

    #[tokio::test]
    async fn a_disk_change_the_engine_has_not_seen_is_a_new_conflict_and_not_overwritten() {
        let mut rig = Rig::in_conflict().await;
        let shown = rig.disk_revision();
        fs::write(rig.path(), "another\n").unwrap();
        rig.keep("draft", &shown).unwrap();
        rig.tick_for(2_000);
        assert!(rig.conflicted());
        assert_eq!(rig.on_disk(), "another\n");
        assert_eq!(rig.history(), [outside(OUTSIDE)]);
    }
}
