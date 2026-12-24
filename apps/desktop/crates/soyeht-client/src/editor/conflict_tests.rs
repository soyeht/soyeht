//! The person's choice between the two texts of a conflict, against the events the engine sends.

use super::{
    ConflictView, EditorCommand, EditorEvent, EditorFile, Failure,
    tests::{doc, open, page_text, read, saved, sent, writes, written},
};
use crate::{Effect, Event, State, testing::event};
use serde_json::{Value, json};
use soyeht_protocol::{
    EngineCapability, EventName, FileConflictChoice, FileDocument,
    client_policy::{EDITOR_CONFLICT_CHANGED, EDITOR_CONFLICT_NOT_TAKEN},
};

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

/// The engine's answer to a choice, out of conflict: the draft keeps its revision, and the disk
/// text is one revision later.
fn kept(keep: FileConflictChoice) -> Event {
    let draft = keep == FileConflictChoice::Draft;
    let mut answer: Value = doc("main", "e1", if draft { 1 } else { 2 }, 1, draft);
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

/// The capabilities of an engine that takes a choice.
fn capabilities() -> Vec<Value> {
    vec![serde_json::to_value(EngineCapability::ConflictChoice).unwrap()]
}

/// One editor pane with a draft, `mine`, and a conflict with version 2 of the disk.
fn in_conflict() -> State {
    let mut state = open(&["mine"], 1);
    state.editors.note_capabilities(&capabilities());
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
    let shown = view(state).unwrap().shown;
    file(state).choose(keep, shown)
}

/// The save a choice sends: on version `disk` of the disk and the draft of `revision`.
fn keep_of(keep: FileConflictChoice, disk: &str, revision: &str) -> EditorCommand {
    EditorCommand::Keep {
        file_id: "main".into(),
        keep,
        disk_revision: disk.into(),
        base_revision: revision.into(),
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
    let shown = view(&state).unwrap().shown;
    // The disk changes again between what the person saw and the press reaching the replica.
    state.apply(conflict(3));
    let effects = file(&mut state).choose(FileConflictChoice::Draft, shown);
    assert_eq!(
        sent(&effects),
        [keep_of(FileConflictChoice::Draft, "2", "1")],
        "the engine refuses it, and both texts stay"
    );
}

#[test]
fn keeping_the_draft_ends_the_banner_and_the_next_write_is_of_the_new_revision() {
    let mut state = in_conflict();
    let effects = choose(&mut state, FileConflictChoice::Draft);
    assert_eq!(
        sent(&effects),
        [keep_of(FileConflictChoice::Draft, "2", "1")]
    );
    assert!(view(&state).unwrap().sending);
    // What is typed while the choice is on its way waits for the answer.
    assert!(sent(&state.editors.insert("e1", "!")).is_empty());
    assert_eq!(page_text(&state), ["mine"]);
    let effects = state.apply(kept(FileConflictChoice::Draft));
    assert_eq!(view(&state), None);
    assert_eq!(page_text(&state), ["!mine"]);
    assert_eq!(writes(&effects)[0].0, "1", "the draft keeps its revision");
    assert_eq!(reads(&effects), 0, "the draft on screen is the file's text");
}

#[test]
fn using_the_disk_version_clears_the_conflict_and_reads_the_page_again() {
    let mut state = in_conflict();
    let effects = choose(&mut state, FileConflictChoice::Disk);
    assert_eq!(
        sent(&effects),
        [keep_of(FileConflictChoice::Disk, "2", "1")]
    );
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
fn a_refused_choice_reads_the_file_again_and_the_conflict_stays_with_its_new_state() {
    let mut state = in_conflict();
    choose(&mut state, FileConflictChoice::Disk);
    let effects = state.apply(failed(true));
    let shown = view(&state).unwrap();
    assert_eq!(shown.trouble, Some(EDITOR_CONFLICT_CHANGED));
    assert!(!shown.sending && shown.asked.is_none());
    assert_eq!(reads(&effects), 1, "{effects:?}");
    assert_eq!(page_text(&state), ["mine"]);
    // The new state is what the next choice names.
    state.apply(conflict(3));
    let effects = choose(&mut state, FileConflictChoice::Draft);
    assert_eq!(
        sent(&effects),
        [keep_of(FileConflictChoice::Draft, "3", "1")]
    );
}

#[test]
fn a_choice_that_got_no_answer_leaves_the_banner_to_be_chosen_again() {
    let mut state = in_conflict();
    choose(&mut state, FileConflictChoice::Draft);
    state.editors.insert("e1", "!");
    let effects = state.apply(failed(false));
    let shown = view(&state).unwrap();
    // The window's failure line says why, as for any request.
    assert!(shown.trouble.is_none() && !shown.sending);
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
    let mut snapshot =
        super::tests::snapshot(vec![crate::testing::pane("e1", "w", "editor")], vec![again]);
    snapshot.capabilities = capabilities();
    let effects = state.apply(Event::Connected(snapshot));
    let shown = view(&state).unwrap();
    assert!(shown.offered && !shown.sending);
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
    // The draft it names is the one with that edit, which is on screen.
    assert_eq!(
        sent(&effects),
        [keep_of(FileConflictChoice::Draft, "2", "2")]
    );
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
    assert!(!view(&state).unwrap().sending);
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

/// The answer of an engine that did not take the choice: the file as it was.
fn not_taken() -> Event {
    let mut answer: Value = doc("main", "e1", 1, 1, true);
    answer["conflicted"] = json!(true);
    answer["diskRevision"] = json!("2");
    Event::Editor(EditorEvent::Kept {
        file_id: "main".into(),
        keep: FileConflictChoice::Disk,
        file: Box::new(serde_json::from_value(answer).unwrap()),
    })
}

#[test]
fn a_late_choice_reads_the_file_and_the_banner_goes() {
    let mut state = in_conflict();
    choose(&mut state, FileConflictChoice::Draft);
    // Another window chose first, and its word has not arrived: the engine refuses this one.
    let effects = state.apply(failed(true));
    assert_eq!(reads(&effects), 1);
    state.apply(read("main", "e1", 1, 0, &["mine"], 1));
    assert_eq!(view(&state), None, "the read says the conflict is over");
}

#[test]
fn an_answer_that_still_says_conflicted_keeps_the_banner_and_says_it_was_not_taken() {
    let mut state = in_conflict();
    choose(&mut state, FileConflictChoice::Disk);
    state.editors.insert("e1", "!");
    let effects = state.apply(not_taken());
    let shown = view(&state).unwrap();
    assert_eq!(shown.trouble, Some(EDITOR_CONFLICT_NOT_TAKEN));
    assert!(!shown.sending);
    // The draft is still on screen and still what is typed into: nothing was replaced.
    assert_eq!(page_text(&state), ["!mine"]);
    assert_eq!(reads(&effects), 0);
}

#[test]
fn an_answer_that_a_newer_conflict_overtook_does_not_end_the_banner() {
    let mut state = in_conflict();
    choose(&mut state, FileConflictChoice::Draft);
    state.apply(conflict(3));
    let effects = state.apply(kept(FileConflictChoice::Draft));
    let shown = view(&state).unwrap();
    assert_eq!(shown.shown.disk_revision, "3");
    assert!(!shown.sending);
    assert_eq!(reads(&effects), 1);
}

#[test]
fn an_engine_that_does_not_take_a_choice_is_offered_none_and_sent_none() {
    let mut state = open(&["mine"], 1);
    state.apply(conflict(2));
    let shown = view(&state).unwrap();
    assert!(!shown.offered);
    file(&mut state).ask_for_disk("2");
    assert_eq!(view(&state).unwrap().asked, None);
    for keep in [FileConflictChoice::Draft, FileConflictChoice::Disk] {
        assert!(
            file(&mut state)
                .choose(keep, shown.shown.clone())
                .is_empty()
        );
    }
    assert!(!view(&state).unwrap().sending);
}

#[test]
fn what_was_said_of_typing_during_a_choice_does_not_outlive_it() {
    let mut state = in_conflict();
    choose(&mut state, FileConflictChoice::Draft);
    state.report("writing_edit_refused", EditorFile::CHOOSING);
    state.apply(failed(true));
    assert_eq!(state.problem(), None);
}

#[test]
fn the_other_window_sees_only_the_banner_go_when_the_draft_is_kept() {
    let (mut here, mut there) = (in_conflict(), in_conflict());
    // The other window has its question open, a mark on a line and a keystroke on its way.
    file(&mut there).ask_for_disk("2");
    file(&mut there).changed_lines = vec![3];
    let typed = there.editors.insert("e1", "!");
    assert_eq!(writes(&typed).len(), 1);
    let before = file(&mut there).selection.clone();
    assert!(file(&mut there).take_reveal(), "typing showed the caret");

    choose(&mut here, FileConflictChoice::Draft);
    // The engine tells both: the same version of the disk and no changed line.
    let told = || {
        event(
            EventName::FileChangedOnDisk,
            json!({"fileId": "main", "diskRevision": "2", "changedLines": []}),
        )
    };
    here.apply(told());
    here.apply(kept(FileConflictChoice::Draft));
    assert_eq!(view(&here), None);
    let effects = there.apply(told());
    assert_eq!(view(&there), None);
    assert!(
        sent(&effects).is_empty(),
        "the read waits for the keystroke"
    );
    assert_eq!(file(&mut there).changed_lines, [3], "the marks stay");
    let effects = there.apply(written("main", "e1", 2, 1));
    assert_eq!(reads(&effects), 1);
    let effects = there.apply(read("main", "e1", 2, 0, &["!mine"], 1));
    assert!(
        sent(&effects).is_empty(),
        "no choice and no write of its own"
    );
    assert_eq!(page_text(&there), ["!mine"]);
    assert_eq!(file(&mut there).selection, before);
    assert!(!file(&mut there).take_reveal(), "the view does not jump");
    assert_eq!(there.problem(), None);
}

/// The file read again while still in conflict: the draft of `revision`, version `disk`.
fn read_conflicted(revision: u64, disk: u64, text: &str) -> Event {
    let mut answer = read("main", "e1", revision, 0, &[text], 1);
    if let Event::Editor(EditorEvent::Page(result)) = &mut answer {
        result.file.conflicted = true;
        result.file.disk_revision = disk.to_string();
    }
    answer
}

#[test]
fn three_refusals_in_a_row_show_one_notice_and_name_the_newest_texts() {
    let mut state = in_conflict();
    for disk in 2..5_u64 {
        let revision = disk - 1;
        let effects = choose(&mut state, FileConflictChoice::Draft);
        let (on_disk, draft) = (disk.to_string(), revision.to_string());
        assert_eq!(
            sent(&effects),
            [keep_of(FileConflictChoice::Draft, &on_disk, &draft)]
        );
        assert_eq!(reads(&state.apply(failed(true))), 1);
        // Another device typed, and the disk changed with it.
        state.apply(read_conflicted(revision + 1, disk + 1, "theirs"));
        let shown = view(&state).unwrap();
        assert_eq!(shown.trouble, Some(EDITOR_CONFLICT_CHANGED));
        assert!(!shown.sending && shown.asked.is_none());
        assert_eq!(state.problem(), None, "the banner says it, once");
    }
}

#[test]
fn what_is_typed_during_a_refused_choice_goes_into_the_text_read_again() {
    let mut state = in_conflict();
    choose(&mut state, FileConflictChoice::Draft);
    state.editors.insert("e1", "!");
    let effects = state.apply(failed(true));
    assert!(writes(&effects).is_empty(), "not into the old draft");
    let effects = state.apply(read_conflicted(2, 2, "more"));
    assert_eq!(page_text(&state), ["!more"]);
    assert_eq!(writes(&effects)[0].0, "2");
}
