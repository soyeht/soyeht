//! The person's choice between the two texts of a conflict, against the events the engine sends.

use super::{
    ConflictView, EditorCommand, EditorEvent, EditorFile, Failure, PaneLoad,
    page::position,
    selection::Selection,
    tests::{doc, open, page_text, read, sent, writes, written},
};
use crate::{Effect, Event, State, testing::event};
use serde_json::{Value, json};
use soyeht_protocol::{
    EngineCapability, EventName, FileConflictChoice, FileDocument,
    client_policy::{EDITOR_CONFLICT_CHANGED, EDITOR_CONFLICT_NOT_TAKEN},
};

/// The engine says the file changed on disk, to version `disk`, while the draft was open.
pub(super) fn conflict(disk: u64) -> Event {
    event(
        EventName::FileConflict,
        json!({
            "fileId": "main", "baseRevision": "1", "draftRevision": "1",
            "diskRevision": disk.to_string()
        }),
    )
}

/// The engine says the disk text is the file's now.
pub(super) fn changed_on_disk(disk: u64) -> Event {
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

/// The file read from the engine: the draft of `revision`, or the disk text once it is the
/// file's, on version `disk` of the disk.
fn read_at(revision: u64, disk: u64, conflicted: bool, text: &str) -> Event {
    let mut answer = read("main", "e1", revision, 0, &[text], 1);
    if let Event::Editor(EditorEvent::Page(result)) = &mut answer {
        result.file.conflicted = conflicted;
        result.file.dirty = conflicted;
        result.file.disk_revision = disk.to_string();
    }
    answer
}

/// The answer to a write that leaves the draft at `revision`, with the disk at version 2.
fn written_on(revision: u64, conflicted: bool) -> Event {
    let mut answer = written("main", "e1", revision, 1);
    if let Event::Editor(EditorEvent::Written { result, .. }) = &mut answer {
        result.file.conflicted = conflicted;
        result.file.disk_revision = "2".into();
    }
    answer
}

/// A read that the engine did not answer, of the page that starts at `from_line`.
fn read_refused(from_line: u32) -> Event {
    Event::Editor(EditorEvent::Failed(Failure::Read {
        file_id: "main".into(),
        from_line,
        attempt: 0,
        reason: "gone".into(),
    }))
}

/// The line each read among `effects` starts at.
fn read_from(effects: &[Effect]) -> Vec<u32> {
    sent(effects)
        .iter()
        .filter_map(|command| match command {
            EditorCommand::Read(page) => Some(page.from_line),
            _ => None,
        })
        .collect()
}

/// One editor pane with a draft, `mine`, and a conflict with version 2 of the disk.
pub(super) fn in_conflict() -> State {
    let mut state = open(&["mine"], 1);
    state.editors.note_capabilities(&capabilities());
    state.apply(conflict(2));
    state
}

pub(super) fn file(state: &mut State) -> &mut EditorFile {
    state.editors.file_of_pane_mut("e1").unwrap()
}

pub(super) fn view(state: &State) -> Option<ConflictView> {
    state.editors.file_of_pane("e1").unwrap().conflict()
}

/// Chooses as the person does, on the version of the disk that is on screen.
pub(super) fn choose(state: &mut State, keep: FileConflictChoice) -> Vec<Effect> {
    let shown = view(state).unwrap().shown;
    file(state).choose(keep, shown)
}

/// The save a choice sends: on version `disk` of the disk and the draft of `revision`.
pub(super) fn keep_of(keep: FileConflictChoice, disk: &str, revision: &str) -> EditorCommand {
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
    // What is typed before the disk text arrives was typed looking at the draft: it is
    // refused, and said to be.
    assert!(sent(&state.editors.insert("e1", "!")).is_empty());
    assert_eq!(page_text(&state), ["mine"]);
    assert_eq!(file(&mut state).dropped_keys, 1);
    let effects = state.apply(read_at(2, 2, false, "theirs"));
    assert_eq!(page_text(&state), ["theirs"]);
    assert!(writes(&effects).is_empty());
    assert_eq!(
        writes(&state.editors.insert("e1", "x"))[0].0,
        "2",
        "the next one is taken"
    );
}

#[test]
fn what_waited_for_the_answer_is_not_typed_into_the_disk_text() {
    let mut state = in_conflict();
    choose(&mut state, FileConflictChoice::Disk);
    state.editors.insert("e1", "!");
    state.apply(kept(FileConflictChoice::Disk));
    let effects = state.apply(read_at(2, 2, false, "theirs"));
    assert_eq!(page_text(&state), ["theirs"]);
    assert!(writes(&effects).is_empty());
    assert_eq!(file(&mut state).dropped_keys, 1);
}

#[test]
fn a_notification_that_overtakes_the_answer_still_holds_the_typing_for_the_disk_text() {
    let mut state = in_conflict();
    choose(&mut state, FileConflictChoice::Disk);
    let effects = state.apply(changed_on_disk(2));
    assert_eq!(view(&state), None);
    assert_eq!(reads(&effects), 1);
    assert!(sent(&state.editors.insert("e1", "!")).is_empty());
    state.apply(read_at(2, 2, false, "theirs"));
    assert_eq!(
        page_text(&state),
        ["theirs"],
        "still waiting for the answer"
    );
    state.apply(kept(FileConflictChoice::Disk));
    let effects = state.apply(read_at(2, 2, false, "theirs"));
    assert_eq!(page_text(&state), ["theirs"]);
    assert!(writes(&effects).is_empty());
}

#[test]
fn a_refused_choice_reads_the_file_again_and_the_conflict_stays_with_its_new_state() {
    let mut state = in_conflict();
    choose(&mut state, FileConflictChoice::Disk);
    let effects = state.apply(failed(true));
    let shown = view(&state).unwrap();
    assert!(!shown.sending && shown.asked.is_none());
    assert_eq!(shown.trouble, None, "not before the file is read");
    assert_eq!(reads(&effects), 1, "{effects:?}");
    assert_eq!(page_text(&state), ["mine"]);
    // The new state is what the next choice names.
    state.apply(read_at(1, 3, true, "mine"));
    assert_eq!(view(&state).unwrap().trouble, Some(EDITOR_CONFLICT_CHANGED));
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

/// A new connection to an engine that takes a choice and lists `file`.
pub(super) fn connect_again(state: &mut State, mut file: Value) -> Vec<Effect> {
    file["diskRevision"] = json!("2");
    let pane = crate::testing::pane("e1", "w", "editor");
    let mut snapshot = super::tests::snapshot(vec![pane], vec![file]);
    snapshot.capabilities = capabilities();
    state.apply(Event::Connected(snapshot))
}

#[test]
fn a_lost_connection_frees_the_choice_and_keeps_the_banner() {
    let mut state = in_conflict();
    choose(&mut state, FileConflictChoice::Draft);
    let mut again = doc("main", "e1", 1, 1, true);
    again["conflicted"] = json!(true);
    let effects = connect_again(&mut state, again);
    let shown = view(&state).unwrap();
    assert!(shown.offered && !shown.sending);
    assert!(
        !sent(&effects)
            .iter()
            .any(|command| matches!(command, EditorCommand::Keep { .. })),
        "a choice is never sent again on its own"
    );
}

// Contract 09 item 15: a write in a conflict raises the draft's revision and nothing else.
#[test]
fn a_choice_waits_for_the_edits_on_their_way_and_is_made_once() {
    let mut state = in_conflict();
    state.editors.insert("e1", "a");
    assert!(sent(&choose(&mut state, FileConflictChoice::Draft)).is_empty());
    assert!(view(&state).unwrap().sending);
    for keep in [FileConflictChoice::Draft, FileConflictChoice::Disk] {
        assert!(sent(&choose(&mut state, keep)).is_empty());
    }
    let effects = state.apply(written_on(2, true));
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
    // The draft was kept there and the engine saved it, which made a version of the disk.
    let mut state = in_conflict();
    let mut told = doc("main", "e1", 1, 1, false);
    told["diskRevision"] = json!("3");
    let by = json!({"actor": {"role": "human_local", "client": "desktop"}, "name": "you"});
    state.apply(event(EventName::FileSaved, json!({"file": told, "by": by})));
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

// Contract 09 item 15: typing goes on in the draft and does not end the conflict.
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
        effects.extend(state.apply(written_on(revision, true)));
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
    state.apply(read_at(2, 2, false, "theirs"));
    assert!(file(&mut state).retype("theirs!", (7, 7)).is_ok());
    assert_eq!(page_text(&state), ["theirs!"]);
}

/// The answer of an engine that did not take the choice: the file as it was. No engine that
/// offers the capability is known to answer so; the client draws whatever the answer says.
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
    assert_eq!(view(&state).unwrap().trouble, None);
    state.apply(read_at(1, 2, false, "mine"));
    assert_eq!(view(&state), None, "the read says the conflict is over");
    assert_eq!(state.problem(), None);
    // Nothing of it is said of a later conflict either.
    state.apply(conflict(3));
    assert_eq!(view(&state).unwrap().trouble, None);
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
    // The other window has its question open, a mark on a line and a keystroke on its way,
    // which reaches the engine after the choice: the draft kept its revision, so it is taken
    // (contract 09 item 15), and there is no conflict left for it to keep.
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
    let effects = there.apply(written_on(2, false));
    assert_eq!(reads(&effects), 1);
    let effects = there.apply(read_at(2, 2, false, "!mine"));
    assert!(
        sent(&effects).is_empty(),
        "no choice and no write of its own"
    );
    assert_eq!(page_text(&there), ["!mine"]);
    assert_eq!(file(&mut there).selection, before);
    assert!(!file(&mut there).take_reveal(), "the view does not jump");
    assert_eq!(there.problem(), None);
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
        state.apply(read_at(revision + 1, disk + 1, true, "theirs"));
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
    let effects = state.apply(read_at(2, 2, true, "more"));
    assert_eq!(page_text(&state), ["!more"]);
    assert_eq!(writes(&effects)[0].0, "2");
}

// The engine before contract 09 item 15 takes a write in a conflict as the end of it.
#[test]
fn an_engine_that_ends_a_conflict_on_a_write_leaves_no_line_behind() {
    let mut state = in_conflict();
    state.editors.insert("e1", "a");
    choose(&mut state, FileConflictChoice::Draft);
    state.editors.insert("e1", "b");
    state.report("writing_edit_refused", EditorFile::CHOOSING);
    let effects = state.apply(written_on(2, false));
    assert_eq!(view(&state), None);
    assert!(!state.editors.is_choosing());
    assert_eq!(state.problem(), None);
    assert_eq!(page_text(&state), ["abmine"]);
    assert_eq!(writes(&effects)[0].0, "2");
    assert!(
        !sent(&effects)
            .iter()
            .any(|command| matches!(command, EditorCommand::Keep { .. })),
        "there is nothing left to choose"
    );
}

/// Checks that the conflict with version 2 of the disk is still the one on screen.
fn assert_still_in_conflict(state: &State) {
    let shown = view(state).expect("the banner stays");
    assert_eq!(shown.shown.disk_revision, "2");
}

// The engine's answers and its notifications come on different threads, so what was sent
// before the notice of a conflict can be applied after it.
#[test]
fn a_page_read_before_the_conflict_does_not_end_it_and_is_read_again() {
    let mut state = in_conflict();
    let effects = state.apply(read("main", "e1", 1, 0, &["older"], 1));
    assert_still_in_conflict(&state);
    assert_eq!(page_text(&state), ["mine"]);
    assert_eq!(reads(&effects), 1);
}

#[test]
fn a_write_answered_before_the_conflict_does_not_end_it() {
    let mut state = open(&["mine"], 1);
    state.editors.note_capabilities(&capabilities());
    state.editors.insert("e1", "a");
    state.apply(conflict(2));
    state.apply(written("main", "e1", 2, 1));
    assert_still_in_conflict(&state);
}

#[test]
fn an_undo_answered_before_the_conflict_does_not_end_it() {
    let mut state = open(&["mine"], 1);
    state.editors.note_capabilities(&capabilities());
    state.editors.replay("e1", false);
    state.apply(conflict(2));
    state.apply(Event::Editor(EditorEvent::Replayed {
        file_id: "main".into(),
        result: Box::new(
            serde_json::from_value(json!({
                "file": doc("main", "e1", 2, 1, true), "applied": true, "changedLines": [0]
            }))
            .unwrap(),
        ),
    }));
    assert_still_in_conflict(&state);
}

#[test]
fn a_read_that_fails_after_the_disk_version_takes_the_draft_down_and_reads_again() {
    let mut state = in_conflict();
    choose(&mut state, FileConflictChoice::Disk);
    state.apply(kept(FileConflictChoice::Disk));
    let effects = state.apply(read_refused(0));
    assert_eq!(read_from(&effects), [0]);
    assert!(!state.editors.is_choosing(), "the choice is over");
    assert!(page_text(&state).is_empty(), "the draft is not typed into");
    // The disk text is still not on screen: a key is refused now as it was before.
    assert!(sent(&state.editors.insert("e1", "!")).is_empty());
    let effects = state.apply(read_at(2, 2, false, "theirs"));
    assert_eq!(page_text(&state), ["theirs"]);
    assert!(writes(&effects).is_empty());
    assert_eq!(writes(&state.editors.insert("e1", "x"))[0].0, "2");
}

#[test]
fn a_disk_text_that_cannot_be_read_leaves_the_pane_to_be_retried() {
    let mut state = in_conflict();
    choose(&mut state, FileConflictChoice::Disk);
    state.apply(kept(FileConflictChoice::Disk));
    state.apply(read_refused(0));
    let effects = state.apply(read_refused(0));
    assert!(
        read_from(&effects).is_empty(),
        "the second read is the last"
    );
    assert_eq!(
        state.editors.pane_load("e1"),
        PaneLoad::Failed("gone".into())
    );
    assert!(!state.editors.is_choosing());
}

#[test]
fn a_lost_connection_while_the_disk_text_is_read_ends_the_wait_and_reads_again() {
    let mut state = in_conflict();
    choose(&mut state, FileConflictChoice::Disk);
    state.apply(kept(FileConflictChoice::Disk));
    let effects = connect_again(&mut state, doc("main", "e1", 2, 1, false));
    assert_eq!(read_from(&effects), [0]);
    assert!(!state.editors.is_choosing());
    assert!(page_text(&state).is_empty(), "the draft is not typed into");
    state.apply(read_at(2, 2, false, "theirs"));
    assert_eq!(page_text(&state), ["theirs"]);
}

/// The connection comes back with `file` as the engine's word on it.
fn connect_with(state: &mut State, file: Value) -> Vec<Effect> {
    let pane = crate::testing::pane("e1", "w", "editor");
    let mut snapshot = super::tests::snapshot(vec![pane], vec![file]);
    snapshot.capabilities = capabilities();
    state.apply(Event::Connected(snapshot))
}

// As after the engine's database was restored: it counts the disk from lower than before.
#[test]
fn a_new_connection_takes_the_snapshots_word_over_a_newer_one_held() {
    let mut state = in_conflict();
    connect_with(&mut state, doc("main", "e1", 1, 1, false));
    assert_eq!(view(&state), None);
    let effects = state.apply(read("main", "e1", 1, 0, &["restored"], 1));
    assert_eq!(page_text(&state), ["restored"]);
    assert!(read_from(&effects).is_empty(), "not read again and again");
}

#[test]
fn a_lost_connection_with_the_disk_version_unanswered_lets_no_key_into_the_disk_text() {
    let mut state = in_conflict();
    choose(&mut state, FileConflictChoice::Disk);
    connect_again(&mut state, doc("main", "e1", 2, 1, false));
    let effects = state.editors.insert("e1", "!");
    assert!(sent(&effects).is_empty(), "{effects:?}");
    assert_eq!(page_text(&state), ["mine"]);
    assert_eq!(file(&mut state).dropped_keys, 1);
    let effects = state.apply(read_at(2, 2, false, "theirs"));
    assert_eq!(page_text(&state), ["theirs"]);
    assert!(writes(&effects).is_empty());
    assert_eq!(writes(&state.editors.insert("e1", "x"))[0].0, "2");
}

#[test]
fn what_is_typed_on_a_page_from_before_the_connection_waits_for_the_page_read_again() {
    let mut state = open(&["mine"], 1);
    connect_with(&mut state, doc("main", "e1", 2, 1, false));
    assert!(sent(&state.editors.insert("e1", "!")).is_empty());
    assert_eq!(page_text(&state), ["mine"]);
    let effects = state.apply(read("main", "e1", 2, 0, &["more"], 1));
    assert_eq!(page_text(&state), ["!more"]);
    assert_eq!(writes(&effects)[0].0, "2");
}

#[test]
fn a_field_on_a_page_from_before_the_connection_is_not_edited() {
    let mut state = open(&["mine"], 1);
    connect_with(&mut state, doc("main", "e1", 2, 1, false));
    assert_eq!(
        file(&mut state).retype("mine!", (5, 5)),
        Err(EditorFile::REREADING)
    );
    state.report("writing_edit_refused", EditorFile::REREADING);
    state.apply(read("main", "e1", 2, 0, &["more"], 1));
    assert_eq!(state.problem(), None);
    assert!(file(&mut state).retype("more!", (5, 5)).is_ok());
}

// The jump is still on its way when the engine ends the conflict, so nothing that was typed can
// be done yet: what else waited is.
#[test]
fn a_reload_that_waited_is_not_left_behind_a_jump_that_is_still_landing() {
    let mut state = in_conflict_far_down();
    state.editors.insert("e1", "a");
    choose(&mut state, FileConflictChoice::Draft);
    let end = Selection::caret(position(2000, 0));
    file(&mut state).place(end);
    state.editors.insert("e1", "b");
    assert!(file(&mut state).reload().is_empty(), "the write is first");
    let effects = state.apply(written_on(2, false));
    assert_eq!(read_from(&effects).len(), 1, "{effects:?}");
}

/// A conflict on a file of 3000 lines whose page starts at line 100.
fn in_conflict_far_down() -> State {
    let mut state = open(&["first"], 3000);
    state.apply(read("main", "e1", 1, 100, &["far"], 3000));
    state.editors.note_capabilities(&capabilities());
    state.apply(conflict(2));
    state
}

#[test]
fn a_disk_text_shorter_than_the_page_is_read_from_its_head() {
    // The answer says how long the disk text is: one line.
    let mut state = in_conflict_far_down();
    choose(&mut state, FileConflictChoice::Disk);
    let effects = state.apply(kept(FileConflictChoice::Disk));
    assert_eq!(read_from(&effects), [0]);

    // A later change of the disk overtakes the answer, so its length is not known, and the
    // engine refuses the page.
    let mut state = in_conflict_far_down();
    choose(&mut state, FileConflictChoice::Disk);
    state.apply(changed_on_disk(3));
    let effects = state.apply(kept(FileConflictChoice::Disk));
    assert_eq!(read_from(&effects), [100]);
    assert_eq!(read_from(&state.apply(read_refused(100))), [0]);
}

// Another client chose the disk text, one line long, while this one showed line 100 of the draft.
#[test]
fn a_page_past_the_end_of_a_disk_text_chosen_elsewhere_is_read_from_the_top() {
    let mut state = in_conflict_far_down();
    assert_eq!(read_from(&state.apply(changed_on_disk(2))), [100]);
    // A key typed into the draft meanwhile is refused: the file has another revision.
    state.editors.insert("e1", "!");
    let refused = Event::Editor(EditorEvent::Failed(Failure::Edit("main".into())));
    assert_eq!(read_from(&state.apply(refused)), [100]);
    assert_eq!(read_from(&state.apply(read_refused(100))), [0]);
    state.apply(read_at(2, 2, false, "theirs"));
    assert_eq!(view(&state), None);
    assert_eq!(page_text(&state), ["theirs"]);
    assert_eq!(writes(&state.editors.insert("e1", "x"))[0].0, "2");
}
