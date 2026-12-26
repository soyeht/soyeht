//! The person's choice between the two texts of a conflict: `file.save` with `keep` (ADR 0047).

use super::{
    conflict_history_tests::{DRAFT, OUTSIDE, mine, outside},
    save_failure_tests::{Rig, TICK_MS},
};
use crate::errors::{Error, Result};
use serde_json::{Value, json};
use soyeht_protocol::Role;
use std::fs;

impl Rig {
    /// The two texts of the conflict as a client shows them now.
    fn shown(&mut self) -> Value {
        let file_id = self.file_id.clone();
        let file = self.fixture.read(&file_id)["file"].clone();
        json!({"baseRevision":file["revision"],"diskRevision":file["diskRevision"]})
    }

    /// `file.save` with the choice `keep`, made on the texts `shown`.
    fn keep(&mut self, keep: &str, shown: &Value) -> Result<Value> {
        let mut params = shown.clone();
        params["fileId"] = json!(self.file_id);
        params["keep"] = json!(keep);
        self.fixture.try_call("file.save", params)
    }

    /// The changed lines of each `file.changed_on_disk` sent since the last call.
    async fn told_to_read_again(&mut self) -> Vec<Value> {
        let frames = self.fixture.notifications().await;
        frames
            .iter()
            .filter(|frame| frame["method"] == "file.changed_on_disk")
            .map(|frame| frame["params"]["changedLines"].clone())
            .collect()
    }

    /// The tab closes, another program writes `text`, and the file is opened again.
    fn reopen_over(&mut self, text: &str) {
        let stored = self.fixture.core.editor.stored(&self.file_id).unwrap();
        let pane = stored.pane_id.clone();
        self.fixture.call(
            "pane.close",
            json!({"paneId":pane,"idempotencyKey":"close"}),
        );
        fs::write(self.path(), text).unwrap();
        let opened = self.fixture.open("main.rs", false);
        assert_eq!(opened["file"]["fileId"], self.file_id.as_str());
    }

    fn assert_refused_as_stale(&mut self, shown: &Value) {
        for keep in ["draft", "disk"] {
            let refused = self.keep(keep, shown);
            assert!(
                matches!(refused, Err(Error::StaleVersion(_))),
                "{keep}: {refused:?}"
            );
        }
    }
}

#[tokio::test]
async fn keeping_the_draft_saves_it_with_the_outside_text_in_history_and_undo_still_works() {
    let mut rig = Rig::in_conflict().await;
    let shown = rig.shown();
    rig.fixture.notifications().await;
    let answer = rig.keep("draft", &shown).unwrap();
    assert_eq!(answer["file"]["conflicted"], false);
    assert_eq!(rig.told_to_read_again().await, [json!([])]);
    assert_eq!(rig.history(), [outside(OUTSIDE)]);
    assert_eq!(rig.on_disk(), OUTSIDE, "the history comes before the save");
    rig.tick_for(TICK_MS);
    assert_eq!(rig.on_disk(), DRAFT);
    assert_eq!(rig.history(), [mine(DRAFT), outside(OUTSIDE)]);

    // The same request again, as after a lost answer, and the opposite one.
    rig.assert_refused_as_stale(&shown);
    rig.change("file.undo", "undo", json!({}));
    assert_eq!(rig.text(), "fn main() {}\n");
}

#[tokio::test]
async fn an_edit_another_client_sends_as_the_draft_is_kept_is_applied() {
    let mut rig = Rig::in_conflict().await;
    let shown = rig.shown();
    rig.keep("draft", &shown).unwrap();
    // The other client knows only the revision from before the choice.
    let start = json!({"line":0,"column":0});
    rig.fixture.call(
        "file.write",
        json!({
            "fileId":rig.file_id,"baseRevision":shown["baseRevision"],"idempotencyKey":"other",
            "author":{"actor":{"role":"human_local","client":"editor-test"},"name":"you"},
            "edits":[{"range":{"start":start,"end":start},"text":"z"}]
        }),
    );
    rig.tick_for(2_000);
    let both = format!("z{DRAFT}");
    assert_eq!(rig.on_disk(), both);
    assert_eq!(rig.history(), [mine(&both), outside(OUTSIDE)]);
}

#[tokio::test]
async fn keeping_the_disk_text_puts_the_draft_in_history_and_writes_nothing() {
    let mut rig = Rig::in_conflict().await;
    rig.fixture.notifications().await;
    let shown = rig.shown();
    let answer = rig.keep("disk", &shown).unwrap();
    assert_eq!(answer["file"]["conflicted"], false);
    assert_eq!(answer["file"]["dirty"], false);
    assert_eq!(rig.text(), OUTSIDE);
    assert_eq!(rig.history(), [mine(DRAFT), outside(OUTSIDE)]);
    assert_eq!(rig.told_to_read_again().await.len(), 1);

    // Neither the request repeated nor the opposite one touches what was typed since.
    rig.type_text("z");
    rig.assert_refused_as_stale(&shown);
    rig.tick_for(2_000);
    assert_eq!(rig.on_disk(), format!("z{OUTSIDE}"));
}

#[tokio::test]
async fn a_choice_made_on_other_texts_or_on_none_is_refused_and_loses_nothing() {
    let mut rig = Rig::in_conflict().await;
    let before = rig.shown();
    fs::write(rig.path(), "another\n").unwrap();
    rig.tick_for(2_000);
    rig.assert_refused_as_stale(&before);
    let before = rig.shown();
    rig.type_text("z");
    rig.assert_refused_as_stale(&before);
    for missing in ["baseRevision", "diskRevision"] {
        let mut shown = rig.shown();
        shown.as_object_mut().unwrap().remove(missing);
        let unnamed = rig.keep("draft", &shown);
        assert!(
            matches!(unnamed, Err(Error::InvalidParams(_))),
            "{unnamed:?}"
        );
    }
    rig.tick_for(61_000);
    assert!(rig.conflicted());
    assert_eq!(rig.on_disk(), "another\n");
    assert_eq!(rig.text(), format!("z{DRAFT}"));
}

#[tokio::test]
async fn keeping_the_draft_after_typing_saves_the_text_typed_last() {
    let mut rig = Rig::in_conflict().await;
    rig.type_text("z");
    rig.tick_for(2_000);
    assert!(rig.conflicted());
    let shown = rig.shown();
    rig.keep("draft", &shown).unwrap();
    rig.tick_for(TICK_MS);
    let typed = format!("z{DRAFT}");
    assert_eq!(rig.on_disk(), typed);
    assert_eq!(rig.history(), [mine(&typed), outside(OUTSIDE)]);
}

#[tokio::test]
async fn keeping_the_disk_after_typing_gives_the_disk_text_and_puts_the_draft_in_history() {
    let mut rig = Rig::in_conflict().await;
    rig.type_text("z");
    let shown = rig.shown();
    rig.keep("disk", &shown).unwrap();
    assert_eq!(rig.text(), OUTSIDE);
    assert_eq!(rig.on_disk(), OUTSIDE);
    assert_eq!(
        rig.history(),
        [mine(&format!("z{DRAFT}")), outside(OUTSIDE)]
    );
}

#[tokio::test]
async fn a_second_outside_change_puts_the_first_one_in_history() {
    let mut rig = Rig::in_conflict().await;
    fs::write(rig.path(), "another\n").unwrap();
    rig.tick_for(2_000);
    assert!(rig.conflicted());
    assert_eq!(rig.history(), [outside(OUTSIDE)]);
    let shown = rig.shown();
    rig.keep("draft", &shown).unwrap();
    rig.tick_for(2_000);
    assert_eq!(
        rig.history(),
        [mine(DRAFT), outside("another\n"), outside(OUTSIDE)]
    );
}

#[tokio::test]
async fn the_draft_written_to_the_disk_from_outside_ends_the_conflict_and_loses_nothing() {
    let mut rig = Rig::in_conflict().await;
    fs::write(rig.path(), DRAFT).unwrap();
    rig.tick_for(2_000);
    assert!(!rig.conflicted());
    assert_eq!(rig.on_disk(), DRAFT);
    assert_eq!(rig.history(), [mine(DRAFT), outside(OUTSIDE)]);
}

#[tokio::test]
async fn an_outside_change_while_a_file_in_a_conflict_is_closed_loses_nothing() {
    let mut rig = Rig::in_conflict().await;
    rig.reopen_over("another\n");
    assert!(rig.conflicted());
    assert_eq!(rig.text(), DRAFT);
    assert_eq!(rig.history(), [outside(OUTSIDE)]);

    let mut rig = Rig::in_conflict().await;
    rig.reopen_over(DRAFT);
    assert!(!rig.conflicted());
    assert_eq!(rig.history(), [mine(DRAFT), outside(OUTSIDE)]);

    let mut rig = Rig::in_conflict().await;
    rig.reopen_over(OUTSIDE);
    assert!(rig.conflicted());
    assert_eq!(rig.history(), []);
}

/// The dispatcher refuses every file request of an agent before this rule is asked, so the test
/// calls the request itself: the choice stays a person's if that list ever changes.
#[tokio::test]
async fn an_agent_may_not_choose() {
    let mut rig = Rig::in_conflict().await;
    let mut params = rig.shown();
    params["fileId"] = json!(rig.file_id);
    let stored = rig.fixture.core.editor.stored(&rig.file_id).unwrap();
    let pane = stored.pane_id.clone();
    let connection = rig.fixture.connection.clone();
    let client = rig.fixture.core.clients.get_mut(&connection).unwrap();
    let person = client.actor.clone();
    let agent = client.actor.as_mut().unwrap();
    agent.role = Role::Agent;
    agent.pane_id = pane;
    for keep in ["draft", "disk"] {
        params["keep"] = json!(keep);
        let refused = rig.fixture.core.file_save(&connection, &params);
        let Err(Error::ForbiddenRole(reason)) = refused else {
            panic!("{refused:?}");
        };
        assert_eq!(reason, "Only a person may choose between two texts");
    }
    let client = rig.fixture.core.clients.get_mut(&connection).unwrap();
    client.actor = person;
    assert!(rig.conflicted());
    assert_eq!(rig.history(), []);
}

#[tokio::test]
async fn a_disk_change_the_engine_has_not_seen_is_a_new_conflict_and_not_overwritten() {
    let mut rig = Rig::in_conflict().await;
    let shown = rig.shown();
    fs::write(rig.path(), "another\n").unwrap();
    rig.keep("draft", &shown).unwrap();
    rig.tick_for(2_000);
    assert!(rig.conflicted());
    assert_eq!(rig.on_disk(), "another\n");
    assert_eq!(rig.history(), [outside(OUTSIDE)]);
}

#[tokio::test]
async fn a_choice_about_a_file_that_is_gone_keeps_the_text_chosen() {
    let mut rig = Rig::in_conflict().await;
    fs::remove_file(rig.path()).unwrap();
    let shown = rig.shown();
    rig.keep("draft", &shown).unwrap();
    rig.tick_for(TICK_MS);
    assert_eq!(
        rig.on_disk(),
        DRAFT,
        "a save the person asks for creates it"
    );

    let mut rig = Rig::in_conflict().await;
    fs::remove_file(rig.path()).unwrap();
    let shown = rig.shown();
    rig.keep("disk", &shown).unwrap();
    rig.tick_for(2_000);
    assert!(!rig.path().exists(), "nothing is written");
    assert_eq!(rig.text(), OUTSIDE);
    assert_eq!(rig.history(), [mine(DRAFT), outside(OUTSIDE)]);
}

#[tokio::test]
async fn a_choice_about_a_file_that_cannot_be_written_tells_only_a_failure_that_is_left() {
    for (keep, failure) in [("draft", json!("denied")), ("disk", Value::Null)] {
        let (mut rig, _disk) = Rig::in_conflict_after_a_refused_save().await;
        let shown = rig.shown();
        rig.keep(keep, &shown).unwrap();
        rig.tick_for(2_000);
        assert_eq!(rig.save_failure(), failure, "{keep}");
        assert_eq!(rig.on_disk(), OUTSIDE);
        assert!(rig.history().contains(&outside(OUTSIDE)));
        let kept = if keep == "draft" { DRAFT } else { OUTSIDE };
        assert_eq!(rig.text(), kept);
    }
}
