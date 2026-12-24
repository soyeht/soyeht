//! The person's choice between the two texts of a conflict, against the events the engine sends.

use super::{
    CHOICE_STALE, CHOICE_UNCONFIRMED, ConflictView, EditorCommand, EditorEvent, EditorFile,
    Failure,
    tests::{doc, open, page_text, read, saved, sent, writes, written},
};
use crate::{Effect, Event, State, testing::event};
use serde_json::{Value, json};
use soyeht_protocol::{EventName, FileConflictChoice, FileDocument};

/// The engine says the file changed on disk, to version `disk`, while the draft was open.
fn conflict(disk: u64) -> Event {
    event(
        EventName::FileConflict,
        json!({
            "fileId": "main", "baseRevision": "1", "draftRevision": "1",
            "diskRevision": disk.to_string()
        }),
    )
}

/// The engine says the disk text is the file's now.
fn changed_on_disk(disk: u64) -> Event {
    event(
        EventName::FileChangedOnDisk,
        json!({"fileId": "main", "diskRevision": disk.to_string(), "changedLines": [0]}),
    )
}

/// The engine's answer to a choice: the file one revision later, out of conflict.
fn kept(keep: FileConflictChoice) -> Event {
    let mut answer: Value = doc("main", "e1", 2, 1, keep == FileConflictChoice::Draft);
    answer["diskRevision"] = json!("2");
    let file: FileDocument = serde_json::from_value(answer).unwrap();
    Event::Editor(EditorEvent::Kept {
        file_id: "main".into(),
        keep,
        file: Box::new(file),
    })
}

fn failed(stale: bool) -> Event {
    Event::Editor(EditorEvent::Failed(Failure::Choice {
        file_id: "main".into(),
        stale,
    }))
}

/// One editor pane with a draft, `mine`, and a conflict with version 2 of the disk.
fn in_conflict() -> State {
    let mut state = open(&["mine"], 1);
    state.apply(conflict(2));
    state
}

fn file(state: &mut State) -> &mut EditorFile {
    state.editors.file_of_pane_mut("e1").unwrap()
}

fn view(state: &State) -> Option<ConflictView> {
    state.editors.file_of_pane("e1").unwrap().conflict()
}

/// Chooses as the person does, on the version of the disk that is on screen.
fn choose(state: &mut State, keep: FileConflictChoice) -> Vec<Effect> {
    let shown = view(state).unwrap().disk_revision;
    file(state).choose(keep, shown)
}

fn keep_of(keep: FileConflictChoice, shown: &str) -> EditorCommand {
    EditorCommand::Keep {
        file_id: "main".into(),
        keep,
        disk_revision: shown.into(),
    }
}

fn reads(effects: &[Effect]) -> usize {
    sent(effects)
        .iter()
        .filter(|command| matches!(command, EditorCommand::Read(_)))
        .count()
}

#[test]
fn the_draft_choice_names_the_version_that_was_on_screen_not_a_newer_one() {
    let mut state = in_conflict();
    let shown = view(&state).unwrap().disk_revision;
    // The disk changes again between what the person saw and the press reaching the replica.
    state.apply(conflict(3));
    let effects = file(&mut state).choose(FileConflictChoice::Draft, shown);
    assert_eq!(
        sent(&effects),
        [keep_of(FileConflictChoice::Draft, "2")],
        "the engine refuses it, and both texts stay"
    );
}

#[test]
fn keeping_the_draft_ends_the_banner_and_the_next_write_is_of_the_new_revision() {
    let mut state = in_conflict();
    let effects = choose(&mut state, FileConflictChoice::Draft);
    assert_eq!(sent(&effects), [keep_of(FileConflictChoice::Draft, "2")]);
    assert!(view(&state).unwrap().sending);
    // What is typed while the choice is on its way waits for the answer.
    assert!(sent(&state.editors.insert("e1", "!")).is_empty());
    assert_eq!(page_text(&state), ["mine"]);
    let effects = state.apply(kept(FileConflictChoice::Draft));
    assert_eq!(view(&state), None);
    assert_eq!(page_text(&state), ["!mine"]);
    assert_eq!(writes(&effects)[0].0, "2");
    assert_eq!(reads(&effects), 0, "the draft on screen is the file's text");
}

#[test]
fn using_the_disk_version_clears_the_conflict_and_reads_the_page_again() {
    let mut state = in_conflict();
    let effects = choose(&mut state, FileConflictChoice::Disk);
    assert_eq!(sent(&effects), [keep_of(FileConflictChoice::Disk, "2")]);
    let effects = state.apply(kept(FileConflictChoice::Disk));
    assert_eq!(view(&state), None);
    assert_eq!(reads(&effects), 1);
    // What is typed before the disk text arrives is typed into it, not into the draft.
    assert!(sent(&state.editors.insert("e1", "!")).is_empty());
    assert_eq!(page_text(&state), ["mine"]);
    let effects = state.apply(read("main", "e1", 2, 0, &["theirs"], 1));
    assert_eq!(page_text(&state), ["!theirs"]);
    assert_eq!(writes(&effects).len(), 1);
}

#[test]
fn a_notification_that_overtakes_the_answer_still_holds_the_typing_for_the_disk_text() {
    let mut state = in_conflict();
    choose(&mut state, FileConflictChoice::Disk);
    let effects = state.apply(changed_on_disk(2));
    assert_eq!(view(&state), None);
    assert_eq!(reads(&effects), 1);
    assert!(sent(&state.editors.insert("e1", "!")).is_empty());
    state.apply(read("main", "e1", 2, 0, &["theirs"], 1));
    assert_eq!(
        page_text(&state),
        ["theirs"],
        "still waiting for the answer"
    );
    state.apply(kept(FileConflictChoice::Disk));
    state.apply(read("main", "e1", 2, 0, &["theirs"], 1));
    assert_eq!(page_text(&state), ["!theirs"]);
}

#[test]
fn a_disk_that_changed_again_is_read_again_and_the_question_stays_open() {
    let mut state = in_conflict();
    choose(&mut state, FileConflictChoice::Disk);
    let effects = state.apply(failed(true));
    let shown = view(&state).unwrap();
    assert_eq!(shown.trouble, Some(CHOICE_STALE));
    assert!(!shown.sending && shown.asked.is_none());
    assert_eq!(reads(&effects), 1, "{effects:?}");
    assert_eq!(page_text(&state), ["mine"]);
    // The new state is what the next choice names.
    state.apply(conflict(3));
    let effects = choose(&mut state, FileConflictChoice::Draft);
    assert_eq!(sent(&effects), [keep_of(FileConflictChoice::Draft, "3")]);
}

#[test]
fn a_choice_the_engine_did_not_confirm_leaves_the_banner_and_says_so() {
    let mut state = in_conflict();
    choose(&mut state, FileConflictChoice::Draft);
    state.editors.insert("e1", "!");
    let effects = state.apply(failed(false));
    let shown = view(&state).unwrap();
    assert_eq!(shown.trouble, Some(CHOICE_UNCONFIRMED));
    assert!(!shown.sending);
    // What waited is typed into the draft, which is still the file on screen.
    assert_eq!(page_text(&state), ["!mine"]);
    assert_eq!(writes(&effects).len(), 1);
}

#[test]
fn a_lost_connection_frees_the_choice_and_keeps_the_banner() {
    let mut state = in_conflict();
    choose(&mut state, FileConflictChoice::Draft);
    let mut again: Value = doc("main", "e1", 1, 1, true);
    again["conflicted"] = json!(true);
    again["diskRevision"] = json!("2");
    let effects = state.apply(Event::Connected(super::tests::snapshot(
        vec![crate::testing::pane("e1", "w", "editor")],
        vec![again],
    )));
    let shown = view(&state).unwrap();
    assert_eq!(shown.trouble, Some(CHOICE_UNCONFIRMED));
    assert!(!shown.sending);
    assert!(
        !sent(&effects)
            .iter()
            .any(|command| matches!(command, EditorCommand::Keep { .. })),
        "a choice is never sent again on its own"
    );
}

#[test]
fn a_choice_waits_for_the_edits_on_their_way_and_is_made_once() {
    let mut state = in_conflict();
    state.editors.insert("e1", "a");
    assert!(sent(&choose(&mut state, FileConflictChoice::Draft)).is_empty());
    assert!(view(&state).unwrap().sending);
    for keep in [FileConflictChoice::Draft, FileConflictChoice::Disk] {
        assert!(sent(&choose(&mut state, keep)).is_empty());
    }
    let effects = state.apply(written("main", "e1", 2, 1));
    assert_eq!(sent(&effects), [keep_of(FileConflictChoice::Draft, "2")]);
}

#[test]
fn a_choice_that_waited_for_a_refused_edit_is_not_made() {
    let mut state = in_conflict();
    state.editors.insert("e1", "a");
    choose(&mut state, FileConflictChoice::Draft);
    let effects = state.apply(Event::Editor(EditorEvent::Failed(Failure::Edit(
        "main".into(),
    ))));
    assert!(
        !sent(&effects)
            .iter()
            .any(|command| matches!(command, EditorCommand::Keep { .. }))
    );
    assert_eq!(view(&state).unwrap().trouble, Some(CHOICE_UNCONFIRMED));
}

#[test]
fn a_choice_made_in_another_window_ends_the_banner() {
    // The draft was kept there: the engine saved it.
    let mut state = in_conflict();
    state.apply(saved("main", "e1", 2, 1));
    assert_eq!(view(&state), None);
    // The disk text was kept there.
    let mut state = in_conflict();
    file(&mut state).ask_for_disk("2");
    let effects = state.apply(changed_on_disk(2));
    assert_eq!(view(&state), None);
    assert_eq!(reads(&effects), 1);
    // A later conflict starts with no question and nothing said.
    state.apply(conflict(3));
    let shown = view(&state).unwrap();
    assert!(shown.asked.is_none() && shown.trouble.is_none());
}

#[test]
fn the_question_is_about_the_version_it_was_asked_for_and_closes_when_the_disk_changes() {
    let mut state = in_conflict();
    file(&mut state).ask_for_disk("2");
    assert_eq!(view(&state).unwrap().asked.as_deref(), Some("2"));
    file(&mut state).drop_question();
    assert_eq!(view(&state).unwrap().asked, None);
    file(&mut state).ask_for_disk("2");
    state.apply(conflict(3));
    assert_eq!(view(&state).unwrap().asked, None);
}

#[test]
fn nothing_the_person_types_chooses_for_them() {
    let mut state = in_conflict();
    let mut effects = state.editors.insert("e1", "a");
    effects.extend(state.editors.insert("e1", "\n"));
    effects.extend(state.editors.delete("e1", true));
    effects.extend(state.editors.paste("e1", "b").unwrap());
    effects.extend(state.editors.replay("e1", false));
    effects.extend(state.editors.save("e1"));
    for revision in 2..=5 {
        let mut answer = written("main", "e1", revision, 1);
        if let Event::Editor(EditorEvent::Written { result, .. }) = &mut answer {
            result.file.conflicted = true;
        }
        effects.extend(state.apply(answer));
    }
    assert!(
        !sent(&effects)
            .iter()
            .any(|command| matches!(command, EditorCommand::Keep { .. })),
        "{effects:?}"
    );
    assert!(view(&state).is_some());
}

#[test]
fn a_field_that_holds_the_whole_text_is_not_edited_while_a_choice_is_on_its_way() {
    let mut state = in_conflict();
    choose(&mut state, FileConflictChoice::Disk);
    // Moving the caret is no edit.
    assert_eq!(file(&mut state).retype("mine", (0, 0)), Ok(Vec::new()));
    assert_eq!(
        file(&mut state).retype("mine!", (5, 5)),
        Err(EditorFile::CHOOSING)
    );
    state.apply(kept(FileConflictChoice::Disk));
    assert_eq!(
        file(&mut state).retype("mine!", (5, 5)),
        Err(EditorFile::CHOOSING),
        "the disk text has not arrived"
    );
    state.apply(read("main", "e1", 2, 0, &["theirs"], 1));
    assert!(file(&mut state).retype("theirs!", (7, 7)).is_ok());
    assert_eq!(page_text(&state), ["theirs!"]);
}
