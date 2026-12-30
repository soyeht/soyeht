//! A quit of the app over the files of a replica (contract 09, item 14a): what it sends, what it
//! says is not in the files and what it keeps.

use super::{
    Because, EditorCommand, Unsent,
    tests::{doc, read, sent, snapshot, type_text, written},
};
use crate::{
    Effect, Event, State,
    quit_rule::UnsentFile,
    testing::{answer, fail_write, pane},
};

/// The pane `e1` of `mode` over the two letters `ab`, with `x` typed into it.
fn typed(mode: &str) -> State {
    let mut state = State::default();
    state.apply(Event::Connected(snapshot(
        vec![pane("e1", "w", mode)],
        vec![doc("main", "e1", 1, 1, false)],
    )));
    state.apply(read("main", "e1", 1, 0, &["ab"], 1));
    if mode == "writing" {
        assert!(!retyped(&mut state, "xab").is_empty());
    } else {
        type_text(&mut state, "x");
    }
    state
}

/// The field of the writing pane now holds `text`.
fn retyped(state: &mut State, text: &str) -> Vec<Effect> {
    state.writing_retype("e1", text, (1, 1)).unwrap()
}

fn writes(effects: &[Effect]) -> usize {
    sent(effects)
        .iter()
        .filter(|command| matches!(command, EditorCommand::Write { .. }))
        .count()
}

fn refuse(state: &mut State) -> Vec<Effect> {
    fail_write(state, "main", Unsent::Refused(Because::Other))
}

fn held(refusal: Option<&str>, may_arrive: bool) -> Vec<UnsentFile> {
    vec![UnsentFile {
        path: "src/main.rs".into(),
        refusal: refusal.map(str::to_owned),
        may_arrive,
    }]
}

#[test]
fn a_quit_sends_again_what_got_no_answer_and_waits_for_it() {
    let mut state = typed("editor");
    fail_write(&mut state, "main", Unsent::Late);
    assert_eq!(state.editors.unsent(), held(None, true));
    assert_eq!(writes(&state.editors.send_for_quit()), 1);
    answer(&mut state, written("main", "e1", 2, 1));
    assert_eq!(state.editors.unsent(), Vec::new());
}

#[test]
fn a_quit_sends_nothing_that_was_refused_or_that_no_connection_can_take() {
    let mut state = typed("editor");
    refuse(&mut state);
    assert_eq!(
        state.editors.unsent(),
        held(Some("The engine said no."), false)
    );
    assert_eq!(writes(&state.editors.send_for_quit()), 0);

    let mut state = typed("editor");
    state.apply(Event::Disconnected("gone".into()));
    assert_eq!(state.editors.unsent(), held(None, false));
    assert_eq!(writes(&state.editors.send_for_quit()), 0);
}

#[test]
fn text_a_writing_document_had_refused_is_kept_while_a_quit_is_decided() {
    let mut state = typed("writing");
    state.editors.send_for_quit();
    refuse(&mut state);
    let kept = held(Some("The engine said no."), false);
    assert_eq!(state.editors.unsent(), kept);
    // The next request finds it refused before, and does not send it again.
    state.editors.end_quit();
    assert_eq!(writes(&state.editors.send_for_quit()), 0);
    assert_eq!(state.editors.unsent(), kept);
    state.editors.end_quit();
    // The person typed on: it goes again, and is dropped when refused, as ever.
    assert_eq!(writes(&retyped(&mut state, "yxab")), 1);
    assert_eq!(state.editors.unsent(), held(None, true));
    refuse(&mut state);
    assert_eq!(state.editors.unsent(), Vec::new());
}

#[test]
fn a_writing_document_drops_what_is_refused_when_no_quit_is_decided() {
    let mut state = typed("writing");
    refuse(&mut state);
    assert_eq!(state.editors.unsent(), Vec::new());
}

#[test]
fn a_cancelled_quit_after_a_refused_writing_write_does_not_leave_an_undo_waiting() {
    let mut state = typed("writing");
    assert!(state.writing_replay("e1", false).is_empty());
    assert!(state.editors.file_of_pane("e1").unwrap().is_landing());
    state.editors.send_for_quit();
    refuse(&mut state);
    state.editors.end_quit();
    assert!(!state.editors.file_of_pane("e1").unwrap().is_landing());
    assert_eq!(writes(&retyped(&mut state, "yxab")), 1);
    let effects = answer(&mut state, written("main", "e1", 2, 1));
    assert!(
        !sent(&effects)
            .iter()
            .any(|command| matches!(command, EditorCommand::Replay { .. }))
    );
}
