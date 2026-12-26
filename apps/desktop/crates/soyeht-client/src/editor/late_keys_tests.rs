//! Keys typed while a choice is on its way, when the choice ends without a yes and another text
//! may have taken the draft's place: they are not typed into it.

use super::{
    conflict_tests::{changed_on_disk, choose, failed, file, in_conflict, read_at, view},
    tests::{page_text, sent, writes},
};
use crate::{Command, Effect, State};
use soyeht_protocol::FileConflictChoice;

/// The person chooses and types before the answer: nothing is written yet.
fn choose_and_type(keep: FileConflictChoice) -> State {
    let mut state = in_conflict();
    choose(&mut state, keep);
    assert!(sent(&state.editors.insert("e1", "!")).is_empty());
    state
}

/// The read that finds the disk version in the draft's place: what waited is not written.
fn finds_the_disk_version(state: &mut State) -> Vec<Effect> {
    let effects = state.apply(read_at(2, 2, false, "theirs"));
    assert_eq!(writes(&effects), []);
    assert_eq!(page_text(state), ["theirs"]);
    assert_eq!(file(state).dropped_keys, 1);
    assert_eq!(view(state), None);
    effects
}

#[test]
fn a_refused_choice_drops_what_waited_when_another_window_took_the_disk_version() {
    let mut state = choose_and_type(FileConflictChoice::Draft);
    state.apply(failed(true));
    finds_the_disk_version(&mut state);
}

#[test]
fn a_refused_choice_types_what_waited_into_a_draft_another_window_kept() {
    let mut state = choose_and_type(FileConflictChoice::Draft);
    state.apply(failed(true));
    let effects = state.apply(read_at(1, 2, false, "mine"));
    assert_eq!(writes(&effects).len(), 1);
    assert_eq!(page_text(&state), ["!mine"]);
    assert_eq!(file(&mut state).dropped_keys, 0);
}

#[test]
fn a_disk_text_read_before_the_refusal_does_not_take_what_waited() {
    let mut state = choose_and_type(FileConflictChoice::Draft);
    state.apply(changed_on_disk(2));
    // The page arrives while the choice is still on its way, so nothing is decided yet.
    let effects = state.apply(read_at(2, 2, false, "theirs"));
    assert_eq!(writes(&effects), []);
    state.apply(failed(true));
    finds_the_disk_version(&mut state);
}

#[test]
fn a_page_read_while_the_choice_is_on_its_way_decides_nothing() {
    let mut state = choose_and_type(FileConflictChoice::Draft);
    // A page a scroll asked for, answered before the engine saw the choice.
    state.apply(read_at(1, 2, true, "mine"));
    state.apply(failed(true));
    finds_the_disk_version(&mut state);
}

#[test]
fn a_disk_choice_whose_answer_is_lost_does_not_type_into_the_disk_text() {
    let mut state = choose_and_type(FileConflictChoice::Disk);
    state.apply(changed_on_disk(2));
    let effects = state.apply(failed(false));
    assert_eq!(writes(&effects), []);
    finds_the_disk_version(&mut state);
}

#[test]
fn a_close_that_waited_for_the_dropped_keys_goes_on() {
    let mut state = choose_and_type(FileConflictChoice::Draft);
    assert!(file(&mut state).close().is_empty());
    state.apply(failed(true));
    let effects = finds_the_disk_version(&mut state);
    let closes = |effect: &Effect| matches!(effect, Effect::Send(Command::ClosePane { .. }));
    assert!(effects.iter().any(closes));
}
