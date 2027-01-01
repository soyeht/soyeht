//! What a writing pane does with an edit the engine refuses, and with a close that waited.

use super::*;
use crate::editor::Failure as EditorFailure;

/// Whether a close of the pane or of its workspace is made.
fn closes(effects: &[Effect]) -> bool {
    effects.iter().any(|effect| {
        matches!(
            effect,
            Effect::Send(Command::ClosePane { .. } | Command::CloseWorkspace { .. })
        )
    })
}

#[test]
fn typing_in_the_field_calls_off_the_close_that_waited_for_it() {
    for workspace_close in [false, true] {
        let mut state = open(&["hello"]);
        state.writing_retype("p1", "hello!", (6, 6)).unwrap();
        let pressed = if workspace_close {
            state.close_workspace_effects("w", &[])
        } else {
            state.close_pane_effects("p1")
        };
        assert!(pressed.is_empty(), "{pressed:?}");
        // The field saying where the caret moved is not typing.
        state.writing_retype("p1", "hello!", (0, 0)).unwrap();
        state.writing_retype("p1", "hello!?", (7, 7)).unwrap();
        let mut effects = answer(&mut state, written(2, 1));
        effects.extend(answer(&mut state, written(3, 1)));
        assert!(!state.editors.file_of_pane("p1").unwrap().has_unsent());
        assert!(!closes(&effects), "{workspace_close}: {effects:?}");
    }
    // A caret that moves leaves it waiting, and it is made.
    let mut state = open(&["hello"]);
    state.writing_retype("p1", "hello!", (6, 6)).unwrap();
    state.close_pane_effects("p1");
    state.writing_retype("p1", "hello!", (0, 0)).unwrap();
    assert!(closes(&answer(&mut state, written(2, 1))));
}

/// `open(["hello"])` with `hello!` typed, its write on its way.
fn typed_hello() -> State {
    let mut state = open(&["hello"]);
    state.writing_retype("p1", "hello!", (6, 6)).unwrap();
    state
}

fn refused(state: &mut State, because: Because) -> Vec<Effect> {
    fail_write(state, "f1", Unsent::Refused(because))
}

fn takes_keys(state: &State) -> bool {
    state.editors.file_of_pane("p1").unwrap().takes_keys()
}

/// The lines the effects put on the failure line.
fn said(effects: &[Effect]) -> Vec<&str> {
    effects
        .iter()
        .filter_map(|effect| match effect {
            Effect::Say(words) => Some(words.as_str()),
            _ => None,
        })
        .collect()
}

fn read_failed(state: &mut State) -> Vec<Effect> {
    state.apply(Event::Editor(EditorEvent::Failed(EditorFailure::Read {
        file_id: "f1".into(),
        from_line: 0,
        attempt: 0,
        reason: "It is gone".into(),
    })))
}

#[test]
fn a_file_changed_under_a_writing_pane_pauses_it_until_the_person_loads_the_other_text() {
    let mut state = typed_hello();
    let effects = refused(&mut state, Because::FileChanged);
    assert!(!reads(&effects), "{effects:?}");
    let file = state.editors.file_of_pane("p1").unwrap();
    assert!(!file.paused().unwrap().retry);
    assert_eq!(whole_text(&state).as_deref(), Some("hello!"));
    assert!(!takes_keys(&state));
    let typed = state.writing_retype("p1", "hello!?", (7, 7)).unwrap();
    assert!(typed.is_empty());
    assert_eq!(whole_text(&state).as_deref(), Some("hello!"));

    let file = state.editors.file_of_pane_mut("p1").unwrap();
    file.ask_discard();
    let asked = file.answer_discard(true);
    let ask = asked.iter().find_map(|effect| match effect {
        Effect::Send(Command::Editor(EditorCommand::Current { ask, .. })) => Some(*ask),
        _ => None,
    });
    let Event::Editor(EditorEvent::Page(read)) = page(2, &["theirs"]) else {
        unreachable!("a page");
    };
    state.apply(Event::Editor(EditorEvent::Current {
        ask: ask.unwrap(),
        read,
    }));
    assert_eq!(whole_text(&state).as_deref(), Some("theirs"));
    assert!(takes_keys(&state));
}

#[test]
fn a_writing_pane_takes_no_key_until_it_shows_the_text_without_the_edit_given_up() {
    let mut state = typed_hello();
    let effects = refused(&mut state, Because::Other);
    assert!(reads(&effects), "{effects:?}");
    assert!(!takes_keys(&state));
    // While the read is on its way a key is not taken, and nothing is said.
    assert!(state.writing_key_refused("p1").is_empty());
    let typed = state.writing_retype("p1", "hello!?", (7, 7)).unwrap();
    assert!(typed.is_empty());
    // The engine's text is of the revision the pane shows, and is taken all the same.
    state.apply(page(1, &["hello"]));
    assert_eq!(whole_text(&state).as_deref(), Some("hello"));
    assert!(takes_keys(&state));
}

#[test]
fn a_page_that_cannot_be_read_is_said_then_and_at_each_key() {
    let mut state = typed_hello();
    refused(&mut state, Because::Other);
    let words = "essay.md: It is gone. Typing is paused. Copy what you need first.";
    assert_eq!(said(&read_failed(&mut state)), [words]);
    assert!(!takes_keys(&state));
    // A key is answered and asks for the page again, whose failure is not said twice.
    let key = state.writing_key_refused("p1");
    assert_eq!(said(&key), [words]);
    assert!(reads(&key), "{key:?}");
    assert!(said(&read_failed(&mut state)).is_empty());
    state.apply(page(2, &["theirs"]));
    assert!(takes_keys(&state));
}

#[test]
fn no_close_that_waited_is_made_when_a_writing_pane_gives_edits_up() {
    let mut state = typed_hello();
    assert!(!closes(&state.close_pane_effects("p1")));
    assert!(!closes(&refused(&mut state, Because::Other)));

    let mut state = typed_hello();
    assert!(!closes(&state.close_workspace_effects("w", &[])));
    assert!(!closes(&refused(&mut state, Because::Other)));
    state.apply(page(1, &["hello"]));
    // And a press again closes it.
    assert!(closes(&state.close_workspace_effects("w", &[])));
}

#[test]
fn a_count_stays_across_a_connection_that_finds_the_pane_paused_over_another_text() {
    let mut state = open(&["hello"]);
    state.apply(structure(1, 3));
    state.writing_retype("p1", "hello!", (6, 6)).unwrap();
    refused(&mut state, Because::FileChanged);
    state.apply(Event::Connected(Snapshot {
        workspaces: vec![workspace("w")],
        panes: vec![writing_pane()],
        files: vec![serde_json::from_value(file(2, 1, false)).unwrap()],
        writing: vec![document(2, 1)],
        ..Snapshot::default()
    }));
    assert_eq!(state.writings.of_pane("p1").unwrap().words(), Some(3));
}

fn connected(revision: u64) -> Event {
    Event::Connected(Snapshot {
        workspaces: vec![workspace("w")],
        panes: vec![writing_pane()],
        files: vec![serde_json::from_value(file(revision, 1, false)).unwrap()],
        writing: vec![document(revision, 1)],
        ..Snapshot::default()
    })
}

fn bold_hello(state: &mut State) -> Vec<Effect> {
    state.writing_format("p1", WritingFormatKind::Bold, "hello!", (0, 5))
}

#[test]
fn a_format_in_a_pane_that_takes_no_key_says_nothing_untrue() {
    let mut state = typed_hello();
    refused(&mut state, Because::FileChanged);
    assert!(said(&bold_hello(&mut state)).is_empty());

    let mut state = typed_hello();
    refused(&mut state, Because::Other);
    assert!(said(&bold_hello(&mut state)).is_empty());
    let words = said(&read_failed(&mut state)).join("");
    assert_eq!(said(&bold_hello(&mut state)), [words.as_str()]);
}

#[test]
fn a_new_connection_says_anew_why_the_page_cannot_be_read() {
    let mut state = typed_hello();
    refused(&mut state, Because::Other);
    read_failed(&mut state);
    state.apply(connected(1));
    assert!(state.writing_key_refused("p1").is_empty());
    assert_eq!(said(&read_failed(&mut state)).len(), 1);
}

#[test]
fn no_count_of_the_engines_is_shown_beside_an_edit_that_was_dropped() {
    let mut state = open(&["hello"]);
    state.apply(structure(1, 3));
    state.writing_retype("p1", "hello!", (6, 6)).unwrap();
    refused(&mut state, Because::Other);
    state.apply(connected(2));
    assert_eq!(state.writings.of_pane("p1").unwrap().words(), Some(3));
    let asked = state.writing_tick(Instant::now());
    assert!(sent_writing(&asked).is_empty(), "{asked:?}");
}

#[test]
fn a_refused_write_in_a_writing_pane_drops_a_waiting_undo() {
    let mut state = typed_hello();
    assert!(sent_replays(&state.writing_replay("p1", false)).is_empty());
    let effects = refused(&mut state, Because::Other);
    assert!(sent_replays(&effects).is_empty(), "{effects:?}");
    assert!(!state.editors.file_of_pane("p1").unwrap().is_landing());
}

#[test]
fn format_uses_the_shown_page_revision_when_the_file_moved_on_elsewhere() {
    let saved = |rev| {
        event(
            EventName::FileSaved,
            json!({
                "file": file(rev, 1, false),
                "by": {"actor": {"role": "human_local", "client": "desktop"}, "name": "you"}
            }),
        )
    };
    let mut state = open(&["hello world"]);
    state.apply(saved(2));
    let effects = bold_first_word(&mut state, "hello world");
    let Some(WritingCommand::Format { base, .. }) = sent_writing(&effects).pop() else {
        panic!("no format: {effects:?}");
    };
    assert_eq!(base, "1");

    // A deferred format settled alongside a reload still uses the shown page revision.
    let mut deferred = typed_hello();
    assert!(sent_writing(&bold_hello(&mut deferred)).is_empty());
    deferred.apply(saved(3));
    let settled = answer(&mut deferred, written(2, 1));
    let Some(WritingCommand::Format { base, .. }) = sent_writing(&settled).pop() else {
        panic!("no settled format: {settled:?}");
    };
    assert_eq!(base, "2");
}

#[test]
fn format_holds_landing_until_the_formatted_page_arrives() {
    let mut state = open(&["hello world"]);
    let effects = bold_first_word(&mut state, "hello world");
    assert_eq!(sent_writing(&effects).len(), 1);
    assert!(state.editors.file_of_pane("p1").unwrap().is_landing());
    assert_eq!(
        state
            .writing_retype("p1", "hello world!", (12, 12))
            .unwrap_err(),
        crate::editor::EditorFile::REREADING
    );
    let read = state.apply(Event::Writing(WritingEvent::Formatted(
        serde_json::from_value(file(2, 1, true)).unwrap(),
    )));
    assert!(reads(&read));
    assert!(state.editors.file_of_pane("p1").unwrap().is_landing());
    state.apply(page(2, &["**hello** world"]));
    assert!(!state.editors.file_of_pane("p1").unwrap().is_landing());
    assert_eq!(whole_text(&state).as_deref(), Some("**hello** world"));

    bold_first_word(&mut state, "**hello** world");
    assert!(state.editors.file_of_pane("p1").unwrap().is_landing());
    state.apply(Event::Writing(WritingEvent::Failed(Failure::Format {
        file_id: "f1".into(),
    })));
    assert!(!state.editors.file_of_pane("p1").unwrap().is_landing());
}
