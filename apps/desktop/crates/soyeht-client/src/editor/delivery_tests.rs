//! Typed text while the engine cannot be reached, or does not answer (contract 09, item 14a).

use super::{
    Because, EditorCommand, Unsent,
    selection::Motion,
    tests::{doc, open, page_text, read, sent, snapshot, type_text, written},
};
use crate::{
    Effect, Event, State,
    testing::{answer, event, fail_write, pane},
};
use serde_json::{Value, json};
use soyeht_protocol::{
    EventName,
    client_policy::{
        CAPS_EDITOR_UNSENT_BYTES, EDITOR_EDITS_FULL, EDITOR_EDITS_HELD, EDITOR_EDITS_PAUSED,
        EDITOR_EDITS_PAUSED_RETRY, EDITOR_EDITS_STALE, EDITOR_NOT_CONNECTED, EDITOR_SAVE_RETRY_MS,
    },
    limits::EDITOR_EDIT_BYTES,
};
use std::time::Duration;

/// A write as it is sent: what it is typed on, its text, its key and how long it waits.
#[derive(Debug, Clone, PartialEq)]
struct Sent {
    base: String,
    text: String,
    key: String,
    after: Duration,
}

fn writes(effects: &[Effect]) -> Vec<Sent> {
    sent(effects)
        .into_iter()
        .filter_map(|command| match command {
            EditorCommand::Write {
                base,
                edits,
                key,
                after,
                ..
            } => Some(Sent {
                base,
                text: edits.into_iter().map(|edit| edit.text).collect(),
                key,
                after,
            }),
            _ => None,
        })
        .collect()
}

fn reads(effects: &[Effect]) -> usize {
    sent(effects)
        .iter()
        .filter(|command| matches!(command, EditorCommand::Read(_)))
        .count()
}

/// The pane `e1` over the two letters `ab`, the caret before them.
fn ab() -> State {
    open(&["ab"], 1)
}

fn disconnect(state: &mut State) {
    state.apply(Event::Disconnected("gone".into()));
}

/// A new connection, the engine's document being `file`.
fn connect_to(state: &mut State, file: Value) -> Vec<Effect> {
    state.apply(Event::Connected(snapshot(
        vec![pane("e1", "w", "editor")],
        vec![file],
    )))
}

fn connect(state: &mut State) -> Vec<Effect> {
    connect_to(state, doc("main", "e1", 1, 1, false))
}

fn unsent(state: &State) -> bool {
    state.editors.file("main").unwrap().has_unsent()
}

fn notice(state: &State) -> Option<&'static str> {
    state.editors.file("main").unwrap().notice()
}

#[test]
fn text_sent_to_an_engine_that_went_away_is_kept_and_sent_again_to_the_next() {
    let mut state = ab();
    let first = writes(&type_text(&mut state, "x"));
    disconnect(&mut state);
    assert!(writes(&fail_write(&mut state, "main", Unsent::Disconnected)).is_empty());
    assert!(unsent(&state));

    let back = connect(&mut state);
    assert_eq!(writes(&back), first, "as it was, with its key");
    assert_eq!(reads(&back), 0, "a page read now would not have the key");
    assert!(unsent(&state));
    assert_eq!(page_text(&state), ["xab"]);

    let taken = answer(&mut state, written("main", "e1", 2, 1));
    assert!(!unsent(&state));
    assert_eq!(reads(&taken), 1);
}

#[test]
fn a_failure_that_comes_before_the_connection_is_known_lost_sends_nothing() {
    let mut state = ab();
    let first = writes(&type_text(&mut state, "x"));
    assert!(writes(&fail_write(&mut state, "main", Unsent::Disconnected)).is_empty());
    disconnect(&mut state);
    assert_eq!(writes(&connect(&mut state)), first);
}

#[test]
fn what_is_typed_without_a_connection_stays_and_follows_in_one_write() {
    let mut state = ab();
    let first = writes(&type_text(&mut state, "x"));
    disconnect(&mut state);
    assert_eq!(notice(&state), Some(EDITOR_NOT_CONNECTED));
    assert!(writes(&type_text(&mut state, "yz")).is_empty());
    assert_eq!(page_text(&state), ["xyzab"]);

    assert_eq!(writes(&connect(&mut state)), first);
    assert_eq!(notice(&state), None);
    let rest = writes(&answer(&mut state, written("main", "e1", 2, 1)));
    let [rest] = rest.as_slice() else {
        panic!("one write for what waited: {rest:?}");
    };
    assert_eq!((rest.base.as_str(), rest.text.as_str()), ("2", "yz"));
}

#[test]
fn a_write_with_no_answer_is_sent_again_shortly_and_its_late_failure_is_not_the_next_ones() {
    let mut state = ab();
    let first = writes(&type_text(&mut state, "x")).remove(0);
    let again = writes(&fail_write(&mut state, "main", Unsent::Late)).remove(0);
    assert_eq!(
        again,
        Sent {
            after: Duration::from_millis(u64::from(EDITOR_SAVE_RETRY_MS)),
            ..first
        }
    );
    // The failure of the first send, heard late, is nothing.
    let stale = state.apply(Event::Editor(super::EditorEvent::Failed(
        super::Failure::Write {
            file_id: "main".into(),
            send: 1,
            why: Unsent::Refused(Because::Other),
            reason: String::new(),
        },
    )));
    assert!(stale.is_empty(), "{stale:?}");
    assert!(unsent(&state));
}

#[test]
fn an_answer_that_would_come_again_is_tried_after_a_growing_wait() {
    let mut state = ab();
    let first = writes(&type_text(&mut state, "x")).remove(0);
    let again = writes(&fail_write(&mut state, "main", Unsent::Recurring)).remove(0);
    let later = writes(&fail_write(&mut state, "main", Unsent::Recurring)).remove(0);
    assert!(Duration::ZERO < again.after && again.after < later.after);
    assert_eq!((later.key, later.text), (first.key, first.text));
    assert_eq!(notice(&state), Some(EDITOR_EDITS_HELD));

    answer(&mut state, written("main", "e1", 2, 1));
    assert_eq!(notice(&state), None);
}

/// The write on its way is refused for `kind`.
fn refuse(state: &mut State, because: Because) -> Vec<Effect> {
    fail_write(state, "main", Unsent::Refused(because))
}

/// `x` typed into `ab` and refused because the disk is full.
fn refused_x() -> State {
    let mut state = ab();
    type_text(&mut state, "x");
    let effects = refuse(&mut state, Because::Other);
    assert!(
        writes(&effects).is_empty() && reads(&effects) == 0,
        "{effects:?}"
    );
    state
}

fn paused(state: &State) -> Option<(String, bool, bool)> {
    let file = state.editors.file("main").unwrap();
    file.paused()
        .map(|paused| (paused.text, paused.retry, paused.load_failed))
}

fn file_mut(state: &mut State) -> &mut super::EditorFile {
    state.editors.file_of_pane_mut("e1").unwrap()
}

#[test]
fn what_the_engine_refuses_stays_on_screen_and_typing_pauses() {
    let mut state = refused_x();
    let why = format!("The engine said no. {EDITOR_EDITS_PAUSED_RETRY}");
    assert_eq!(paused(&state), Some((why, true, false)));
    assert!(unsent(&state));
    assert!(type_text(&mut state, "y").is_empty());
    assert!(state.editors.replay("e1", false).is_empty());
    // The undo that was not taken does not leave the keys after it waiting.
    assert!(!state.editors.file("main").unwrap().is_landing());
    // Nor does a page nobody asked a discard for take the text away.
    state.apply(read("main", "e1", 1, 0, &["ab"], 1));
    assert_eq!(page_text(&state), ["xab"]);
    assert!(paused(&state).is_some());
    state.editors.motion("e1", Motion::LineEnd, false);
    assert_eq!(state.editors.copy("e1"), None);

    // It outlives the connection, and the next one does not send it by itself.
    disconnect(&mut state);
    assert_eq!(notice(&state), Some(EDITOR_NOT_CONNECTED));
    assert!(writes(&connect(&mut state)).is_empty());
    assert!(paused(&state).is_some() && unsent(&state));
    assert_eq!(notice(&state), None);
}

#[test]
fn trying_again_sends_what_was_refused_once_more_as_it_was() {
    let mut state = ab();
    let first = writes(&type_text(&mut state, "x"));
    refuse(&mut state, Because::Other);
    assert_eq!(writes(&file_mut(&mut state).try_again()), first);
    assert_eq!(paused(&state), None);
    refuse(&mut state, Because::Other);
    assert!(paused(&state).is_some());
}

#[test]
fn what_is_asked_before_or_while_typing_is_paused_is_not_done_later() {
    let mut state = ab();
    type_text(&mut state, "x");
    // Asked while the write was on its way.
    assert!(file_mut(&mut state).close().is_empty());
    assert!(state.close_workspace_effects("w").is_empty());
    refuse(&mut state, Because::Other);
    // Asked while typing is paused.
    assert!(file_mut(&mut state).close().is_empty());
    assert!(file_mut(&mut state).save().is_empty());
    assert!(state.close_workspace_effects("w").is_empty());
    file_mut(&mut state).try_again();
    let effects = answer(&mut state, written("main", "e1", 2, 1));
    let asked = effects
        .iter()
        .any(|effect| matches!(effect, Effect::Send(_)));
    assert!(!asked, "{effects:?}");
}

#[test]
fn text_typed_on_a_file_that_is_gone_is_not_offered_again() {
    let mut state = ab();
    type_text(&mut state, "x");
    refuse(&mut state, Because::FileChanged);
    let why = format!("{EDITOR_EDITS_STALE} {EDITOR_EDITS_PAUSED}");
    assert_eq!(paused(&state), Some((why, false, false)));
    assert!(file_mut(&mut state).try_again().is_empty());
    assert!(paused(&state).is_some());
}

#[test]
fn only_an_answered_question_discards_and_only_once_the_current_text_is_here() {
    let mut state = refused_x();
    // No question, no discard.
    assert!(file_mut(&mut state).answer_discard(true).is_empty());
    file_mut(&mut state).ask_discard();
    assert!(file_mut(&mut state).paused().unwrap().asks);
    assert!(file_mut(&mut state).answer_discard(false).is_empty());
    assert!(!file_mut(&mut state).paused().unwrap().asks);
    assert_eq!(page_text(&state), ["xab"]);

    // The text cannot be loaded without a connection, or when the read fails.
    disconnect(&mut state);
    file_mut(&mut state).ask_discard();
    assert!(file_mut(&mut state).answer_discard(true).is_empty());
    assert!(paused(&state).unwrap().2);
    connect(&mut state);
    file_mut(&mut state).ask_discard();
    assert_eq!(reads(&file_mut(&mut state).answer_discard(true)), 1);
    file_mut(&mut state).read_failed(0);
    assert!(paused(&state).unwrap().2);
    assert!(unsent(&state));
    // Nor when the connection ends before the text is here.
    file_mut(&mut state).ask_discard();
    file_mut(&mut state).answer_discard(true);
    disconnect(&mut state);
    assert!(paused(&state).unwrap().2);
    connect(&mut state);
    assert!(unsent(&state));

    file_mut(&mut state).ask_discard();
    file_mut(&mut state).answer_discard(true);
    state.apply(read("main", "e1", 1, 0, &["ab"], 1));
    assert_eq!(paused(&state), None);
    assert!(!unsent(&state));
    assert_eq!(page_text(&state), ["ab"]);
    assert_eq!(writes(&type_text(&mut state, "z")).len(), 1);
}

#[test]
fn a_writing_document_has_no_line_for_a_refusal_and_drops_it() {
    let mut state = ab();
    file_mut(&mut state).retype("xab", (1, 1)).unwrap();
    let effects = refuse(&mut state, Because::Other);
    assert_eq!(reads(&effects), 1);
    assert_eq!(paused(&state), None);
    assert!(!unsent(&state));
}

/// The engine telling that somebody else moved the file to `revision`.
fn saved_at(state: &mut State, revision: u64) {
    state.apply(super::tests::saved("main", "e1", revision, 1));
}

#[test]
fn a_key_is_written_on_the_text_it_was_typed_on_not_on_one_heard_of_since() {
    let mut state = ab();
    // The file moved on and its page has not been read yet: the key is on the old one.
    saved_at(&mut state, 5);
    assert_eq!(writes(&type_text(&mut state, "x")).remove(0).base, "1");

    // The next one waits behind the write, and is typed on what that write made.
    let mut state = ab();
    type_text(&mut state, "x");
    type_text(&mut state, "y");
    saved_at(&mut state, 5);
    let next = writes(&answer(&mut state, written("main", "e1", 2, 1))).remove(0);
    assert_eq!(next.base, "2");
}

fn conflicted(disk: u64) -> Value {
    let mut file = doc("main", "e1", 1, 1, true);
    file["conflicted"] = json!(true);
    file["diskRevision"] = json!(disk.to_string());
    file
}

#[test]
fn a_conflict_found_on_reconnecting_is_not_chosen_by_what_was_typed_before_it() {
    let mut state = ab();
    disconnect(&mut state);
    type_text(&mut state, "x");
    let back = connect_to(&mut state, conflicted(2));
    assert!(writes(&back).is_empty(), "{back:?}");
    assert_eq!(notice(&state), Some(EDITOR_EDITS_HELD));
    assert!(unsent(&state));

    // Typing over the conflict on screen keeps the draft.
    let typed = writes(&type_text(&mut state, "y"));
    assert_eq!(typed.len(), 1);
}

/// `x` sent and `y` behind it, then a conflict the engine tells of and keeps over the write of
/// `x`.
fn held_behind_a_conflict() -> State {
    let mut state = ab();
    type_text(&mut state, "x");
    type_text(&mut state, "y");
    state.apply(event(
        EventName::FileConflict,
        json!({
            "fileId": "main", "baseRevision": "1",
            "draftRevision": "2", "diskRevision": "2"
        }),
    ));
    let mut taken = written("main", "e1", 2, 1);
    if let Event::Editor(super::EditorEvent::Written { result, .. }) = &mut taken {
        result.file = serde_json::from_value(conflicted(2)).unwrap();
        result.file.revision = "2".into();
    }
    assert!(writes(&answer(&mut state, taken)).is_empty());
    state
}

#[test]
fn a_conflict_told_while_a_key_waits_holds_it() {
    let state = held_behind_a_conflict();
    assert!(unsent(&state));
    assert_eq!(notice(&state), Some(EDITOR_EDITS_HELD));
}

#[test]
fn what_a_conflict_held_is_sent_once_somebody_else_ends_it() {
    let mut state = held_behind_a_conflict();
    let ended = state.apply(super::tests::saved("main", "e1", 3, 1));
    let next = writes(&ended).remove(0);
    assert_eq!((next.base.as_str(), next.text.as_str()), ("2", "y"));
    assert_eq!(notice(&state), None);
}

#[test]
fn a_full_queue_takes_no_more_keys_and_says_so() {
    let mut state = ab();
    disconnect(&mut state);
    let block = "x".repeat(EDITOR_EDIT_BYTES);
    for _ in 0..CAPS_EDITOR_UNSENT_BYTES / block.len() {
        state.editors.paste("e1", &block).unwrap();
    }
    assert_eq!(notice(&state), Some(EDITOR_EDITS_FULL));
    let before = page_text(&state);
    type_text(&mut state, "y");
    assert_eq!(page_text(&state), before);
}

#[test]
fn an_undo_is_not_taken_while_nothing_can_be_sent_and_no_key_waits_for_it() {
    // Asked without a connection.
    let mut state = ab();
    disconnect(&mut state);
    type_text(&mut state, "x");
    assert!(state.editors.replay("e1", false).is_empty());
    type_text(&mut state, "y");
    assert_eq!(page_text(&state), ["xyab"]);

    // Asked behind a write, and the connection ends before that write is answered.
    let mut state = ab();
    type_text(&mut state, "x");
    state.editors.replay("e1", false);
    disconnect(&mut state);
    type_text(&mut state, "y");
    assert_eq!(page_text(&state), ["xyab"]);
    connect(&mut state);
    let after = answer(&mut state, written("main", "e1", 2, 1));
    assert!(!replays(&after), "{after:?}");

    // Asked behind a write that got no answer in time: not made after it is sent again.
    let mut state = ab();
    type_text(&mut state, "x");
    state.editors.replay("e1", false);
    fail_write(&mut state, "main", Unsent::Late);
    let after = answer(&mut state, written("main", "e1", 2, 1));
    assert!(!replays(&after), "{after:?}");

    // Asked while a write that already failed is on its way again.
    let mut state = ab();
    type_text(&mut state, "x");
    fail_write(&mut state, "main", Unsent::Late);
    state.editors.replay("e1", false);
    let after = answer(&mut state, written("main", "e1", 2, 1));
    assert!(!replays(&after), "{after:?}");
}

fn replays(effects: &[Effect]) -> bool {
    sent(effects)
        .iter()
        .any(|command| matches!(command, EditorCommand::Replay { .. }))
}

#[test]
fn moving_the_caret_still_works_without_a_connection() {
    let mut state = ab();
    disconnect(&mut state);
    state.editors.motion("e1", Motion::LineEnd, false);
    type_text(&mut state, "x");
    assert_eq!(page_text(&state), ["abx"]);
    state.apply(read("main", "e1", 1, 0, &["ab"], 1));
    assert_eq!(page_text(&state), ["abx"], "an old page is not taken");
}
