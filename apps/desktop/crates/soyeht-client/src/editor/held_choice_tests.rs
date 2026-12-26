//! The choice of a conflict while the engine does not have all that was typed (contract 09, items
//! 14a and 15): the draft goes to it before it is kept, and stays here when the disk is chosen.

use super::{
    EditorCommand, EditorEvent,
    conflict_tests::{capabilities, choose, failed, keep_of, view},
    delivery_tests::held_behind_a_conflict,
    tests::{doc, sent, writes, written},
};
use crate::{Event, State};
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

#[test]
fn keeping_the_draft_sends_what_was_held_before_the_choice() {
    let mut state = held();
    let effects = choose(&mut state, FileConflictChoice::Draft);
    assert_eq!(writes(&effects).len(), 1);
    assert_eq!(sent(&effects).len(), 1, "{effects:?}");

    let mut taken = written("main", "e1", 3, 1);
    if let Event::Editor(EditorEvent::Written { result, .. }) = &mut taken {
        result.file.conflicted = true;
        result.file.disk_revision = "2".into();
    }
    let effects = crate::testing::answer(&mut state, taken);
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

    let mut file = doc("main", "e1", 3, 1, false);
    file["diskRevision"] = json!("2");
    let effects = state.apply(Event::Editor(EditorEvent::Kept {
        file_id: "main".into(),
        keep: FileConflictChoice::Disk,
        file: Box::new(serde_json::from_value(file).unwrap()),
    }));
    assert!(!has_unsent(&state));
    assert!(matches!(sent(&effects)[..], [EditorCommand::Read(_)]));
}

#[test]
fn a_disk_choice_that_is_refused_loses_nothing_that_was_held() {
    let mut state = held();
    choose(&mut state, FileConflictChoice::Disk);
    let effects = state.apply(failed(true));
    assert!(writes(&effects).is_empty(), "{effects:?}");
    assert!(has_unsent(&state));
    let shown = view(&state).unwrap();
    assert!(!shown.sending);
    assert_eq!(shown.trouble, Some(EDITOR_CONFLICT_CHANGED));
}
