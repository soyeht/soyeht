//! A conflict between a draft and the disk stays until the person chooses, and what they choose
//! puts the text it replaces in the file's local history first (ADR 0047).

use super::save_failure_tests::{Rig, Scripted, scripted_rig};
use serde_json::{Value, json};
use std::{fs, io, sync::Arc};

pub(super) const OUTSIDE: &str = "fn main() {}\nlost-token-42\n";
pub(super) const DRAFT: &str = "// fn main() {}\n";

impl Rig {
    /// The person types, and another program writes the file before the draft is saved.
    pub(super) async fn in_conflict() -> Self {
        let mut rig = Self::new().await;
        rig.type_text("// ");
        fs::write(rig.path(), OUTSIDE).unwrap();
        rig.tick_for(2_000);
        assert!(rig.conflicted());
        assert_eq!(rig.on_disk(), OUTSIDE);
        assert_eq!(rig.history(), Vec::<(String, String)>::new());
        rig
    }

    /// The same after a save that was refused, over files that still refuse one.
    pub(super) async fn in_conflict_after_a_refused_save() -> (Self, Arc<Scripted>) {
        let (mut rig, disk) = scripted_rig().await;
        disk.fail_with(Some(io::ErrorKind::PermissionDenied));
        rig.type_text("// ");
        rig.tick_for(2_000);
        assert_eq!(rig.save_failure(), "denied");
        fs::write(rig.path(), OUTSIDE).unwrap();
        rig.tick_for(61_000);
        assert!(rig.conflicted());
        (rig, disk)
    }

    pub(super) fn on_disk(&self) -> String {
        fs::read_to_string(self.path()).unwrap()
    }

    pub(super) fn conflicted(&mut self) -> bool {
        let file_id = self.file_id.clone();
        self.fixture.read(&file_id)["file"]["conflicted"] == true
    }

    /// The conflict stands with `draft`: the disk keeps the outside text, and nothing is saved.
    fn assert_waiting_with(&mut self, draft: &str) {
        assert!(self.conflicted());
        assert_eq!(self.on_disk(), OUTSIDE);
        assert_eq!(self.text(), draft);
        assert_eq!(self.history(), []);
    }

    pub(super) fn text(&mut self) -> String {
        let file_id = self.file_id.clone();
        self.fixture.text(&file_id)
    }

    /// The versions of the file, newest first.
    fn versions(&mut self) -> Vec<Value> {
        let file_id = self.file_id.clone();
        self.fixture
            .call("file.history", json!({"fileId":file_id,"limit":50}))["items"]
            .as_array()
            .unwrap()
            .clone()
    }

    /// Whose text and which text each version of the file holds, newest first.
    pub(super) fn history(&mut self) -> Vec<(String, String)> {
        let versions = self.versions();
        let store = &self.fixture.core.store;
        versions
            .iter()
            .map(|version| {
                let id = version["versionId"].as_str().unwrap();
                let stored = store.file_version(&self.file_id, id).unwrap().unwrap();
                (stored.version.author.name, stored.content.to_string())
            })
            .collect()
    }

    /// `method` on the file at its current revision, with `more` parameters.
    pub(super) fn change(&mut self, method: &str, key: &str, more: Value) -> Value {
        let file_id = self.file_id.clone();
        let revision = self.fixture.read(&file_id)["file"]["revision"].clone();
        let mut params = json!({"fileId":file_id,"baseRevision":revision,"idempotencyKey":key});
        params
            .as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        self.fixture.call(method, params)
    }
}

pub(super) fn outside(text: &str) -> (String, String) {
    ("external change".into(), text.into())
}

pub(super) fn mine(text: &str) -> (String, String) {
    ("you".into(), text.into())
}

#[tokio::test]
async fn a_key_after_a_blocked_save_and_an_outside_write_does_not_end_the_conflict() {
    let (mut rig, disk) = Rig::in_conflict_after_a_refused_save().await;
    assert_eq!(
        rig.save_failure(),
        Value::Null,
        "a conflict is not a failed save"
    );
    disk.fail_with(None);
    rig.tick_for(61_000);
    assert_eq!(rig.on_disk(), OUTSIDE, "no save fires when it could again");

    rig.type_text("z");
    rig.tick_for(61_000);
    rig.assert_waiting_with("z// fn main() {}\n");
}

#[tokio::test]
async fn typing_in_a_conflict_changes_the_draft_and_schedules_no_save() {
    let mut rig = Rig::in_conflict().await;
    let author = json!({"actor":{"role":"human_local","client":"editor-test"},"name":"you"});
    let start = json!({"line":0,"column":0});
    let edits = json!([{"range":{"start":start,"end":start},"text":"z"}]);
    let reply = rig.change("file.write", "z", json!({"author":author,"edits":edits}));
    assert_eq!(reply["file"]["conflicted"], true);
    rig.tick_for(2_000);
    rig.assert_waiting_with("z// fn main() {}\n");
}

#[tokio::test]
async fn undo_redo_and_replace_in_a_conflict_keep_it_and_schedule_no_save() {
    let mut rig = Rig::in_conflict().await;
    let undone = rig.change("file.undo", "undo", json!({}));
    assert_eq!(undone["file"]["conflicted"], true);
    rig.tick_for(2_000);
    rig.assert_waiting_with("fn main() {}\n");

    let redone = rig.change("file.redo", "redo", json!({}));
    assert_eq!(redone["file"]["conflicted"], true);
    rig.tick_for(2_000);
    rig.assert_waiting_with(DRAFT);

    let query = json!({"text":"main","caseSensitive":true,"wholeWord":false,"regex":false});
    let replaced = rig.change(
        "file.replace",
        "replace",
        json!({"query":query,"replacement":"run"}),
    );
    assert_eq!(replaced["file"]["conflicted"], true);
    rig.tick_for(2_000);
    rig.assert_waiting_with("// fn run() {}\n");
}

#[tokio::test]
async fn restoring_a_version_in_a_conflict_keeps_the_draft_and_the_outside_text() {
    let mut rig = Rig::new().await;
    rig.type_text("// ");
    rig.tick_for(2_000);
    let saved = rig.versions()[0]["versionId"].clone();
    rig.type_text("z");
    fs::write(rig.path(), OUTSIDE).unwrap();
    rig.tick_for(2_000);
    assert!(rig.conflicted());

    rig.change("file.revert", "revert", json!({"versionId":saved}));
    let replaced = [mine("z// fn main() {}\n"), outside(OUTSIDE), mine(DRAFT)];
    assert_eq!(rig.history(), replaced);
    assert_eq!(rig.on_disk(), OUTSIDE, "the history comes before the save");
    rig.tick_for(2_000);

    assert_eq!(rig.on_disk(), DRAFT);
    assert_eq!(rig.history()[0], mine(DRAFT));
    assert_eq!(rig.history()[1..], replaced);
}

/// While a save keeps failing, what the person typed is only in the draft.
#[tokio::test]
async fn restoring_a_version_over_a_draft_that_cannot_be_saved_keeps_the_draft() {
    let (mut rig, disk) = scripted_rig().await;
    rig.type_text("// ");
    rig.tick_for(2_000);
    let saved = rig.versions()[0]["versionId"].clone();
    disk.fail_with(Some(io::ErrorKind::PermissionDenied));
    rig.type_text("z");
    rig.tick_for(2_000);
    assert_eq!(rig.save_failure(), "denied");

    rig.change("file.revert", "revert", json!({"versionId":saved}));
    let kept = [mine("z// fn main() {}\n"), mine(DRAFT)];
    assert_eq!(rig.history(), kept);
    // The restored text says what the disk does, so replacing it adds nothing.
    rig.change("file.revert", "again", json!({"versionId":saved}));
    assert_eq!(rig.history(), kept);
}

/// Two texts of more than 25 MiB are over the byte limit of a history. The draft is in no other
/// place, so neither the revert nor the save after it takes it out.
#[tokio::test]
async fn restoring_a_version_in_a_conflict_of_a_large_file_keeps_the_draft() {
    let mut rig = Rig::new().await;
    // A read shows the first 20 lines, so the long ones come after.
    let long = format!("{}\n", "x".repeat(1024 * 1024)).repeat(26);
    let large = format!("x{}{long}", "\n".repeat(20));
    fs::write(rig.path(), &large).unwrap();
    rig.tick_for(2_000);
    let first = rig.versions()[0]["versionId"].clone();
    rig.type_text("z");
    fs::write(rig.path(), format!("y{large}")).unwrap();
    rig.tick_for(2_000);
    assert!(rig.conflicted());
    let starts = |rig: &mut Rig| -> Vec<_> {
        let texts = rig.history().into_iter();
        texts.map(|(name, text)| (name, text[..1].into())).collect()
    };

    rig.change("file.revert", "revert", json!({"versionId":first}));
    assert_eq!(starts(&mut rig)[..2], [mine("z"), outside("y")]);
    rig.tick_for(2_000);
    assert!(rig.on_disk() == large, "the restored version is saved");
    assert_eq!(starts(&mut rig), [mine("x"), mine("z"), outside("y")]);
}

#[tokio::test]
async fn saving_in_a_conflict_writes_nothing_and_leaves_both_texts() {
    let mut rig = Rig::in_conflict().await;
    rig.type_text("z");
    let answer = rig.save_again();
    assert_eq!(answer["file"]["conflicted"], true);
    assert_eq!(answer["file"]["dirty"], true);
    rig.tick_for(61_000);
    rig.assert_waiting_with("z// fn main() {}\n");
}
