//! The choice of a conflict while the engine does not have all that was typed (contract 09, items
//! 14a and 15): the draft goes to it before it is kept, and stays here when the disk is chosen.

use super::{
    Because, EditorCommand, EditorEvent, Unsent,
    conflict_tests::{
        capabilities, changed_on_disk, choose, conflict, failed, file, in_conflict, keep_of, kept,
        read_at, read_refused, view,
    },
    delivery_tests::held_behind_a_conflict,
    tests::{doc, page_text, sent, writes, written},
};
use crate::{Event, State, testing::fail_write};
use serde_json::json;
use soyeht_protocol::{FileConflictChoice, client_policy::EDITOR_CONFLICT_CHANGED};

/// The draft at revision 2 in conflict with version 2 of the disk, and a key held behind it.
fn held() -> State {
    let mut state = held_behind_a_conflict();
    state.editors.note_capabilities(&capabilities());
    state
}

fn has_unsent(state: &State) -> bool {
    state.editors.file("main").unwrap().has_unsent()
}

fn kept_disk(state: &mut State) -> Vec<crate::Effect> {
    let mut file = doc("main", "e1", 3, 1, false);
    file["diskRevision"] = json!("2");
    state.apply(Event::Editor(EditorEvent::Kept {
        file_id: "main".into(),
        keep: FileConflictChoice::Disk,
        file: Box::new(serde_json::from_value(file).unwrap()),
    }))
}

fn written_conflicted(revision: u64) -> Event {
    let mut taken = written("main", "e1", revision, 1);
    if let Event::Editor(EditorEvent::Written { result, .. }) = &mut taken {
        result.file.conflicted = true;
        result.file.disk_revision = "2".into();
    }
    taken
}

#[test]
fn keeping_the_draft_sends_what_was_held_before_the_choice() {
    let mut state = held();
    let effects = choose(&mut state, FileConflictChoice::Draft);
    assert_eq!(writes(&effects).len(), 1);
    assert_eq!(sent(&effects).len(), 1, "{effects:?}");

    let effects = crate::testing::answer(&mut state, written_conflicted(3));
    assert!(sent(&effects).contains(&keep_of(FileConflictChoice::Draft, "2", "3")));
}

#[test]
fn using_the_disk_version_sends_nothing_held_and_drops_it_once_taken() {
    let mut state = held();
    let effects = choose(&mut state, FileConflictChoice::Disk);
    assert_eq!(
        sent(&effects),
        [keep_of(FileConflictChoice::Disk, "2", "2")]
    );
    assert!(has_unsent(&state), "it is kept until the engine answers");

    let effects = kept_disk(&mut state);
    assert!(!has_unsent(&state));
    assert!(matches!(sent(&effects)[..], [EditorCommand::Read(_)]));
}

#[test]
fn a_disk_choice_that_did_not_arrive_loses_nothing_that_was_held() {
    let mut state = held();
    let before = page_text(&state);
    choose(&mut state, FileConflictChoice::Disk);
    let effects = state.apply(failed(false));
    assert!(sent(&effects).is_empty(), "{effects:?}");
    assert!(has_unsent(&state));
    assert_eq!(page_text(&state), before);
    assert!(!view(&state).unwrap().sending);
}

#[test]
fn a_disk_choice_refused_as_stale_shows_the_text_there_is_now() {
    // The disk changed again, another window typed into the draft, or the conflict was ended.
    for (revision, disk, conflicted) in [(2, 3, true), (3, 2, true), (3, 2, false)] {
        let mut state = held();
        choose(&mut state, FileConflictChoice::Disk);
        let effects = state.apply(failed(true));
        assert!(writes(&effects).is_empty(), "{effects:?}");
        assert!(matches!(sent(&effects)[..], [EditorCommand::Read(_)]));
        assert!(!has_unsent(&state));

        let effects = state.apply(read_at(revision, disk, conflicted, "theirs"));
        assert!(sent(&effects).is_empty(), "{effects:?}");
        assert_eq!(page_text(&state), ["theirs"]);
        assert_eq!(view(&state).is_some(), conflicted);
        if let Some(shown) = view(&state) {
            assert_eq!(shown.trouble, Some(EDITOR_CONFLICT_CHANGED));
            let retry = choose(&mut state, FileConflictChoice::Disk);
            let (disk, revision) = (disk.to_string(), revision.to_string());
            let named = keep_of(FileConflictChoice::Disk, &disk, &revision);
            assert_eq!(sent(&retry), [named]);
        }
    }
}

#[test]
fn keys_typed_after_a_refused_disk_choice_go_into_the_text_there_is_now() {
    let mut state = held();
    choose(&mut state, FileConflictChoice::Disk);
    state.editors.insert("e1", "!");
    state.apply(failed(true));
    // The text that held the dropped edits is not typed into, nor shown again on a reconnection.
    assert!(sent(&state.editors.insert("e1", "?")).is_empty());
    let effects = state.apply(read_at(2, 3, true, "mine"));
    assert_eq!(writes(&effects).len(), 1);
    assert_eq!(page_text(&state).concat().replace(['!', '?'], ""), "mine");

    for lost in [read_refused(0), Event::Disconnected("gone".into())] {
        let mut state = held();
        choose(&mut state, FileConflictChoice::Disk);
        state.apply(failed(true));
        state.apply(lost);
        assert!(file(&mut state).page.is_none());
    }
}

#[test]
fn a_failed_disk_choice_after_the_conflict_ended_discards_held_edits() {
    let mut state = held();
    choose(&mut state, FileConflictChoice::Disk);
    state.apply(changed_on_disk(2));
    let effects = state.apply(failed(true));
    assert!(writes(&effects).is_empty(), "{effects:?}");
    assert!(!has_unsent(&state));
    assert!(
        matches!(sent(&effects)[..], [EditorCommand::Read(_)]),
        "{effects:?}"
    );
    state.apply(read_at(2, 2, false, "theirs"));
    assert_eq!(page_text(&state), ["theirs"]);
}

#[test]
fn using_the_disk_version_drops_deferred_commands() {
    let mut state = super::conflict_tests::in_conflict();
    state.editors.insert("e1", "a");
    state.editors.save("e1");
    state.editors.replay("e1", false);
    super::conflict_tests::file(&mut state).reload();
    assert!(sent(&choose(&mut state, FileConflictChoice::Disk)).is_empty());

    let keeping = sent(&crate::testing::answer(&mut state, written_conflicted(2)));
    assert!(keeping.contains(&keep_of(FileConflictChoice::Disk, "2", "2")));
    let of_the_draft = |command: &EditorCommand| {
        matches!(
            command,
            EditorCommand::Save(_) | EditorCommand::Replay { .. }
        )
    };
    assert!(!keeping.iter().any(of_the_draft), "{keeping:?}");
    let effects = kept_disk(&mut state);
    assert!(
        matches!(sent(&effects)[..], [EditorCommand::Read(_)]),
        "{effects:?}"
    );
    state.apply(super::conflict_tests::read_at(3, 2, false, "theirs"));
    assert!(!state.editors.file("main").unwrap().is_landing());
}

#[test]
fn a_draft_kept_over_a_disk_that_changes_again_asks_once_more() {
    let mut state = super::conflict_tests::in_conflict();
    state.editors.insert("e1", "a");
    state.editors.insert("e1", "\n");
    assert!(sent(&choose(&mut state, FileConflictChoice::Draft)).is_empty());
    state.editors.insert("e1", "b");
    state.apply(super::conflict_tests::conflict(3));

    let mut taken = written_conflicted(2);
    if let Event::Editor(EditorEvent::Written { result, .. }) = &mut taken {
        result.file.disk_revision = "3".into();
    }
    // The key pressed after the choice joins the draft, nothing is sent over a version the
    // person has not seen, and the conflict is asked about again.
    let effects = crate::testing::answer(&mut state, taken);
    assert!(sent(&effects).is_empty(), "{effects:?}");
    let shown = view(&state).unwrap();
    assert!(!shown.sending);
    assert_eq!(shown.trouble, Some(EDITOR_CONFLICT_CHANGED));
    let page = super::conflict_tests::file(&mut state).page.as_ref();
    assert!(page.unwrap().line(1).unwrap().text.starts_with('b'));

    // A choice made on the version before the last one asks again too.
    let mut late = shown.shown;
    late.disk_revision = "2".into();
    let effects = super::conflict_tests::file(&mut state).choose(FileConflictChoice::Draft, late);
    assert!(sent(&effects).is_empty(), "{effects:?}");
    assert!(!view(&state).unwrap().sending);
    let effects = choose(&mut state, FileConflictChoice::Draft);
    assert_eq!(writes(&effects).len(), 1, "{effects:?}");
}

#[test]
fn discarding_against_an_older_disk_revision_keeps_the_refusal() {
    let mut state = in_conflict();
    state.editors.insert("e1", "x");
    fail_write(&mut state, "main", Unsent::Refused(Because::FileChanged));
    file(&mut state).ask_discard();
    assert!(!file(&mut state).answer_discard(true).is_empty());
    state.apply(conflict(3));

    let Event::Editor(EditorEvent::Page(stale)) = read_at(1, 2, false, "mine") else {
        unreachable!()
    };
    let effects = file(&mut state).current(1, &stale);
    assert!(effects.is_empty(), "{effects:?}");
    assert!(file(&mut state).paused().unwrap().load_failed);
    assert!(!file(&mut state).takes_keys());
    assert!(has_unsent(&state));
    assert_eq!(page_text(&state), ["xmine"]);
}

#[test]
fn an_overtaken_draft_choice_keeps_the_newer_page_revision_for_held_keys() {
    let mut state = in_conflict();
    choose(&mut state, FileConflictChoice::Draft);
    assert!(sent(&state.editors.insert("e1", "!")).is_empty());
    state.apply(changed_on_disk(2));
    state.apply(read_at(2, 2, false, "newer"));

    let effects = state.apply(kept(FileConflictChoice::Draft));
    assert_eq!(page_text(&state), ["!newer"]);
    assert_eq!(file(&mut state).page.as_ref().unwrap().revision, "2");
    assert_eq!(writes(&effects)[0].0, "2");
}
