//! Closing while the engine lacks typed text (contract 09, item 14a), through the whole `State`,
//! and what keeps the engine from dropping that text on its own.

use super::{
    Because, EditorCommand, EditorFile, Unsent,
    delivery_tests::listed,
    selection::Motion,
    tab_tests::two_read,
    tests::{closes, doc, open, sent, snapshot, type_text, written},
};
use crate::{
    Command, Effect, Event, State,
    pane_close::Closing,
    testing::{answer, cases, event, fail_write, pane, text},
};
use serde_json::json;
use soyeht_protocol::{
    EventName,
    client_policy::{
        EDITOR_EDITS_CLOSE_AGAIN, EDITOR_EDITS_CLOSE_CONFLICT, EDITOR_EDITS_CLOSE_HELD,
        EDITOR_EDITS_CLOSE_OFFLINE, EDITOR_EDITS_HELD, EDITOR_EDITS_LOST_ON_CLOSE,
        EDITOR_NOT_CONNECTED,
    },
};

/// The question whose yes loses what was typed, when the pane asks it.
fn asked(state: &State) -> Option<Closing> {
    state
        .file_close_question("e1")
        .and_then(|(question, loses)| loses.then_some(question))
}

/// The lines the effects say on the window's failure line.
fn said(effects: &[Effect]) -> Vec<&str> {
    effects
        .iter()
        .filter_map(|effect| match effect {
            Effect::Say(text) => Some(text.as_str()),
            _ => None,
        })
        .collect()
}

fn about_main(words: &str) -> String {
    format!("main.rs: {words}")
}

fn closes_workspace(effects: &[Effect]) -> bool {
    effects
        .iter()
        .any(|effect| matches!(effect, Effect::Send(Command::CloseWorkspace { .. })))
}

fn question() -> Option<Closing> {
    Some(Closing::asking(
        "Close main.rs?",
        EDITOR_EDITS_LOST_ON_CLOSE,
    ))
}

/// `x` typed into `ab` and on its way.
fn typed_x() -> State {
    let mut state = open(&["ab"], 1);
    type_text(&mut state, "x");
    state
}

/// A close of `x` that stopped because its write got no answer.
fn failed_close() -> State {
    let mut state = typed_x();
    assert!(!closes(&state.close_pane_effects("e1")));
    let effects = fail_write(&mut state, "main", Unsent::Late);
    assert_eq!(said(&effects), [about_main(EDITOR_EDITS_CLOSE_AGAIN)]);
    state
}

fn disconnect(state: &mut State) -> Vec<Effect> {
    state.apply(Event::Disconnected("gone".into()))
}

fn connect(state: &mut State) -> Vec<Effect> {
    state.apply(Event::Connected(snapshot(
        vec![pane("e1", "w", "editor")],
        vec![doc("main", "e1", 1, 1, false)],
    )))
}

fn refuse(state: &mut State) -> Vec<Effect> {
    fail_write(state, "main", Unsent::Refused(Because::Other))
}

fn taken(state: &mut State, revision: u64) -> Vec<Effect> {
    answer(state, written("main", "e1", revision, 1))
}

fn pane_closed(state: &mut State) -> Vec<Effect> {
    state.apply(event(
        EventName::PaneClosed,
        json!({"paneId": "e1", "workspaceId": "w"}),
    ))
}

#[test]
fn a_close_after_a_failed_write_asks_and_yes_closes_and_only_then_drops() {
    let mut state = failed_close();
    assert_eq!(asked(&state), question());
    // A yes to another question closes nothing, and says why.
    let other = state.close_pane_effects("e1");
    assert!(!closes(&other), "{other:?}");
    assert_eq!(said(&other), [about_main(EDITOR_EDITS_CLOSE_AGAIN)]);

    let yes = state.close_losing_effects("e1");
    assert!(closes(&yes), "{yes:?}");
    // The text is there until the engine says the pane is closed.
    assert!(state.editors.file("main").unwrap().has_unsent());
    assert_eq!(pane_closed(&mut state), []);
    assert!(state.editors.file("main").is_none());
}

#[test]
fn a_keystroke_an_edit_taken_or_a_new_connection_starts_a_failed_close_over() {
    let mut state = failed_close();
    type_text(&mut state, "y");
    assert_eq!(asked(&state), None);

    let mut state = typed_x();
    type_text(&mut state, "y");
    state.close_pane_effects("e1");
    fail_write(&mut state, "main", Unsent::Late);
    assert_eq!(asked(&state), question());
    taken(&mut state, 2);
    assert_eq!(asked(&state), None);

    let mut state = failed_close();
    disconnect(&mut state);
    connect(&mut state);
    assert_eq!(asked(&state), None);
}

#[test]
fn without_a_connection_the_pane_stays_and_says_so_even_to_yes() {
    let mut state = failed_close();
    disconnect(&mut state);
    assert_eq!(asked(&state), None);
    for effects in [
        state.close_pane_effects("e1"),
        state.close_losing_effects("e1"),
    ] {
        assert!(!closes(&effects), "{effects:?}");
        assert_eq!(said(&effects), [about_main(EDITOR_EDITS_CLOSE_OFFLINE)]);
    }
}

#[test]
fn a_press_of_close_sends_at_once_and_the_pane_closes_when_the_engine_has_the_edits() {
    let mut state = typed_x();
    fail_write(&mut state, "main", Unsent::Late);
    let pressed = sent(&state.close_pane_effects("e1"));
    assert!(
        matches!(pressed.as_slice(), [EditorCommand::Write { after, .. }] if after.is_zero()),
        "{pressed:?}"
    );
    assert!(closes(&taken(&mut state, 2)));
}

#[test]
fn a_close_that_waits_stops_when_the_engine_refuses_and_is_not_made_later() {
    let mut state = typed_x();
    state.close_pane_effects("e1");
    let refused = refuse(&mut state);
    assert_eq!(said(&refused), [about_main(EDITOR_EDITS_CLOSE_HELD)]);
    assert_eq!(asked(&state), question());
    state.editors.file_of_pane_mut("e1").unwrap().try_again();
    assert!(!closes(&taken(&mut state, 2)));
}

#[test]
fn a_close_that_waits_stops_when_the_connection_ends_and_is_not_made_later() {
    let mut state = typed_x();
    state.close_pane_effects("e1");
    assert_eq!(
        said(&disconnect(&mut state)),
        [about_main(EDITOR_EDITS_CLOSE_OFFLINE)]
    );
    connect(&mut state);
    assert!(!closes(&taken(&mut state, 2)));
}

#[test]
fn a_close_that_waits_stops_when_a_conflict_is_found_which_is_then_asked_about() {
    let mut state = typed_x();
    type_text(&mut state, "y");
    state.close_pane_effects("e1");
    let found = state.apply(event(
        EventName::FileConflict,
        json!({
            "fileId": "main", "baseRevision": "1", "draftRevision": "2",
            "diskRevision": "2"
        }),
    ));
    assert_eq!(said(&found), [about_main(EDITOR_EDITS_CLOSE_CONFLICT)]);
    assert_eq!(asked(&state), question());
}

#[test]
fn a_tab_that_stays_keeps_the_keyboard() {
    let mut state = two_read(Vec::new());
    state.focus_pane("e1");
    state.editors.insert("e1", "x");
    disconnect(&mut state);
    let effects = state.editor_close_tab("e1");
    assert!(
        !effects
            .iter()
            .any(|effect| matches!(effect, Effect::FocusPane(_))),
        "{effects:?}"
    );
}

/// Two tabs of a workspace, `a.rs` and `b.rs`, each with a key on its way.
fn two_typed() -> State {
    let mut state = two_read(vec![pane("t1", "w", "terminal")]);
    state.editors.insert("e1", "x");
    state.editors.insert("e2", "y");
    state
}

#[test]
fn a_workspace_close_names_the_files_it_would_lose_and_waits_for_the_others() {
    let mut state = two_typed();
    fail_write(&mut state, "a", Unsent::Refused(Because::Other));
    let losing = state.panes_asked_about("w");
    assert_eq!(losing, ["e1"]);
    let Some(Closing::Confirm { message, .. }) = state.workspace_close_question("w", &losing)
    else {
        panic!("a question");
    };
    assert!(
        message.starts_with(&format!("a.rs: {EDITOR_EDITS_LOST_ON_CLOSE} The processes")),
        "{message}"
    );
    assert!(!closes_workspace(
        &state.close_workspace_effects("w", &losing)
    ));
    assert!(closes_workspace(&answer(
        &mut state,
        written("b", "e2", 2, 1)
    )));
}

#[test]
fn a_workspace_close_called_off_by_typing_says_nothing_later() {
    let mut state = two_typed();
    assert!(!closes_workspace(&state.close_workspace_effects("w", &[])));
    state.editors.insert("e1", "z");
    let failed = fail_write(&mut state, "b", Unsent::Late);
    assert_eq!(said(&failed), Vec::<&str>::new());
}

#[test]
fn a_file_the_question_did_not_name_holds_the_workspace_and_the_others_are_sent() {
    let mut state = two_typed();
    fail_write(&mut state, "a", Unsent::Refused(Because::Other));
    fail_write(&mut state, "b", Unsent::Late);
    let effects = state.close_workspace_effects("w", &[]);
    assert!(!closes_workspace(&effects), "{effects:?}");
    assert_eq!(said(&effects), [format!("a.rs: {EDITOR_EDITS_CLOSE_HELD}")]);
    assert_eq!(sent(&effects).len(), 1, "{effects:?}");
    // No close waits for the one that was sent, so nothing is said of one when it does not
    // come through; the next question names it all the same.
    let failed = fail_write(&mut state, "b", Unsent::Late);
    assert_eq!(said(&failed), Vec::<&str>::new());
    assert_eq!(state.panes_asked_about("w").len(), 2);
}

#[test]
fn a_workspace_close_that_does_not_start_keeps_no_answer() {
    let mut state = two_typed();
    fail_write(&mut state, "a", Unsent::Refused(Because::Other));
    fail_write(&mut state, "b", Unsent::Refused(Because::Other));
    let effects = state.close_workspace_effects("w", &["e1".to_owned()]);
    assert!(!closes_workspace(&effects), "{effects:?}");
    // The yes about `a.rs` was to a close that was not made: what takes its pane now is said.
    let gone = pane_closed(&mut state);
    assert!(matches!(gone.as_slice(), [Effect::Lost(_)]), "{gone:?}");
}

#[test]
fn a_workspace_close_that_loses_a_write_stops_and_marks_every_file_that_fails() {
    let mut state = two_typed();
    assert!(state.close_workspace_effects("w", &[]).is_empty());
    for file in ["a", "b"] {
        let effects = fail_write(&mut state, file, Unsent::Late);
        assert_eq!(
            said(&effects).last(),
            Some(&format!("{file}.rs: {EDITOR_EDITS_CLOSE_AGAIN}").as_str())
        );
    }
    let mut asked = state.panes_asked_about("w");
    asked.sort();
    assert_eq!(asked, ["e1", "e2"]);
    assert!(!closes_workspace(&answer(
        &mut state,
        written("a", "e1", 2, 1)
    )));
}

#[test]
fn a_command_the_engine_cannot_take_is_told_and_not_kept() {
    // Without a connection, with and without text waiting.
    let mut state = open(&["ab"], 1);
    disconnect(&mut state);
    assert_eq!(
        said(&state.editors.replay("e1", false)),
        [about_main(EDITOR_NOT_CONNECTED)]
    );
    type_text(&mut state, "x");
    let held = about_main(EDITOR_EDITS_HELD);
    assert_eq!(said(&state.editors.save("e1")), [held.as_str()]);
    assert_eq!(said(&state.editors.replay("e1", true)), [held.as_str()]);

    // A save of text that got no answer sends it again, and is told all the same.
    let mut state = typed_x();
    fail_write(&mut state, "main", Unsent::Late);
    let saved = state.editors.save("e1");
    assert_eq!(said(&saved), [held.as_str()]);
    assert!(
        matches!(
            sent(&saved).as_slice(),
            [EditorCommand::Write { after, .. }] if after.is_zero()
        ),
        "{saved:?}"
    );

    // A save that waited for a write that then got no answer.
    let mut state = typed_x();
    assert!(state.editors.save("e1").is_empty());
    let failed = fail_write(&mut state, "main", Unsent::Late);
    assert_eq!(said(&failed), [held.as_str()]);
    let later = sent(&taken(&mut state, 2));
    assert!(
        !later
            .iter()
            .any(|command| matches!(command, EditorCommand::Save(_))),
        "{later:?}"
    );
}

#[test]
fn a_pane_that_closes_under_unsent_text_says_which() {
    let gone = [Effect::Lost(vec!["src/main.rs".into()])];
    let mut state = typed_x();
    assert_eq!(pane_closed(&mut state), gone);

    // Also when a new connection finds that the engine has no such file any more.
    let mut state = typed_x();
    disconnect(&mut state);
    let back = state.apply(Event::Connected(snapshot(Vec::new(), Vec::new())));
    assert!(back.contains(&gone[0]), "{back:?}");
}

#[test]
fn a_tab_in_conflict_asks_before_it_closes_and_loses_nothing() {
    let mut state = open(&["ab"], 1);
    assert_eq!(state.file_close_question("e1"), None);
    let mut conflicted = doc("main", "e1", 1, 1, true);
    conflicted["conflicted"] = json!(true);
    disconnect(&mut state);
    state.apply(Event::Connected(snapshot(
        vec![pane("e1", "w", "editor")],
        vec![conflicted.clone()],
    )));
    let said = "Its changes conflict with the file on disk. The draft stays on the computer.";
    assert_eq!(
        state.file_close_question("e1"),
        Some((Closing::asking("Close main.rs?", said), false))
    );
    // The yes is a press of close: nothing is dropped, and nothing is asked twice.
    assert!(closes(&state.close_pane_effects("e1")));
    // A writing document shows no conflict, and asks by its own rule.
    let mut state = State::default();
    state.apply(Event::Connected(snapshot(
        vec![pane("e1", "w", "writing")],
        vec![conflicted],
    )));
    assert_eq!(state.file_close_question("e1"), None);
}

#[test]
fn a_yes_that_the_file_no_longer_needs_sends_the_edits_before_it_closes() {
    let mut state = typed_x();
    refuse(&mut state);
    assert_eq!(asked(&state), question());
    // The person had the question on screen when the edits were sent again.
    state.editors.file_of_pane_mut("e1").unwrap().try_again();
    let yes = state.close_losing_effects("e1");
    assert!(!closes(&yes), "{yes:?}");
    assert!(closes(&taken(&mut state, 2)));
    // Taken before the yes: it closes, and there is nothing to drop.
    let mut state = typed_x();
    taken(&mut state, 2);
    assert!(closes(&state.close_losing_effects("e1")));
    // A press that another question's yes makes does not drop what is now held.
    let mut state = typed_x();
    refuse(&mut state);
    let effects = state.close_pane_effects("e1");
    assert!(!closes(&effects), "{effects:?}");
}

#[test]
fn a_workspace_yes_that_a_file_no_longer_needs_waits_for_that_file() {
    let mut state = two_typed();
    fail_write(&mut state, "a", Unsent::Refused(Because::Other));
    let losing = state.panes_asked_about("w");
    state.editors.file_of_pane_mut("e1").unwrap().try_again();
    assert!(!closes_workspace(
        &state.close_workspace_effects("w", &losing)
    ));
    assert!(!closes_workspace(&answer(
        &mut state,
        written("b", "e2", 2, 1)
    )));
    assert!(closes_workspace(&answer(
        &mut state,
        written("a", "e1", 2, 1)
    )));
}

/// Two tabs, the second on screen with a key on its way and its close pressed.
fn closing_the_second_tab() -> (State, Vec<Effect>) {
    let mut state = two_read(vec![pane("t1", "w", "terminal")]);
    state.focus_pane("e1");
    state.focus_pane("e2");
    state.editors.insert("e2", "y");
    let pressed = state.editor_close_tab("e2");
    (state, pressed)
}

fn second_closed(state: &mut State) -> Vec<Effect> {
    state.apply(event(
        EventName::PaneClosed,
        json!({"paneId": "e2", "workspaceId": "w"}),
    ))
}

#[test]
fn a_tab_that_closes_after_its_edits_hands_over_then_and_only_from_the_screen() {
    let previous = Effect::FocusPane("e1".into());
    let (mut state, pressed) = closing_the_second_tab();
    assert!(!pressed.contains(&previous), "{pressed:?}");
    answer(&mut state, written("b", "e2", 2, 1));
    assert_eq!(second_closed(&mut state), [previous]);
    // The person went elsewhere while it waited: nothing takes them back.
    let (mut state, _) = closing_the_second_tab();
    state.focus_pane("t1");
    answer(&mut state, written("b", "e2", 2, 1));
    assert!(second_closed(&mut state).is_empty());
}

/// The paths the effects ask the engine to make permanent tabs of, each before any write.
fn pins(effects: &[Effect]) -> Vec<String> {
    let commands = sent(effects);
    let first_write = commands
        .iter()
        .position(|command| matches!(command, EditorCommand::Write { .. }));
    commands
        .into_iter()
        .enumerate()
        .filter_map(|(at, command)| match command {
            EditorCommand::Pin { path, .. } => {
                assert!(first_write.is_none_or(|write| at < write), "after a write");
                Some(path)
            }
            _ => None,
        })
        .collect()
}

#[test]
fn a_preview_is_pinned_before_the_first_text_typed_in_it_is_sent() {
    let mut state = open(&["ab"], 1);
    listed(&mut state, Some("1"));
    assert_eq!(pins(&type_text(&mut state, "x")), ["src/main.rs"]);
    // Once on a connection.
    type_text(&mut state, "y");
    assert!(pins(&taken(&mut state, 2)).is_empty());
    // A new one may not have had it: asked again for what is still to be sent.
    type_text(&mut state, "z");
    disconnect(&mut state);
    listed(&mut state, Some("2"));
    let back = state.apply(Event::Connected(snapshot(
        vec![pane("e1", "w", "editor")],
        vec![doc("main", "e1", 2, 1, true)],
    )));
    assert_eq!(pins(&back), ["src/main.rs"]);
}

#[test]
fn a_permanent_tab_and_a_writing_document_are_not_pinned() {
    let mut state = open(&["ab"], 1);
    listed(&mut state, None);
    assert!(pins(&type_text(&mut state, "x")).is_empty());

    // The second write of a field's text leaves through the replica, as the first of a tab does.
    let mut state = open(&["ab"], 1);
    let file = state.editors.file_of_pane_mut("e1").unwrap();
    file.retype("xab", (1, 1)).unwrap();
    file.retype("xyab", (2, 2)).unwrap();
    let next = taken(&mut state, 2);
    assert_eq!(sent(&next).len(), 1, "{next:?}");
    assert!(pins(&next).is_empty());
}

#[test]
fn what_the_person_does_while_a_close_waits_is_as_the_vector_says() {
    for case in cases("editor-close", "waiting") {
        let mut state = typed_x();
        let pressed = match text(&case["close"]) {
            "tab" => state.close_pane_effects("e1"),
            "workspace" => state.close_workspace_effects("w", &[]),
            other => panic!("{other}"),
        };
        assert!(!closes(&pressed) && !closes_workspace(&pressed));
        let mut effects = match text(&case["did"]) {
            "type" => type_text(&mut state, "y"),
            "move" => state.editors.motion("e1", Motion::DocumentStart, false),
            other => panic!("{other}"),
        };
        effects.extend(taken(&mut state, 2));
        if state
            .editors
            .file("main")
            .is_some_and(EditorFile::has_unsent)
        {
            effects.extend(taken(&mut state, 3));
        }
        assert!(!state.editors.file("main").unwrap().has_unsent());
        let closed = closes(&effects) || closes_workspace(&effects);
        assert_eq!(closed, text(&case["then"]) == "close", "{}", case["name"]);
        // A close that was called off is made by the next press.
        if !closed {
            let again = state.close_pane_effects("e1");
            assert!(closes(&again), "{}: {again:?}", case["name"]);
        }
    }
}

fn waiting_workspace_close() -> State {
    let mut state = typed_x();
    assert!(!closes_workspace(&state.close_workspace_effects("w", &[])));
    state
}

#[test]
fn a_pane_closing_under_a_waiting_workspace_close_calls_it_off_when_text_is_lost() {
    let mut state = waiting_workspace_close();
    assert!(matches!(
        pane_closed(&mut state).as_slice(),
        [Effect::Lost(_)]
    ));
    // An unrelated editor event of another workspace must not fire the cancelled close later.
    let other = state.apply(Event::Editor(super::EditorEvent::Failed(
        super::Failure::OpenFailed("other".into()),
    )));
    assert!(!closes_workspace(&other), "{other:?}");
}

#[test]
fn a_pane_closing_under_a_waiting_workspace_close_finishes_at_once_when_nothing_is_lost() {
    let mut state = waiting_workspace_close();
    // The write reached the engine before the pane closed, so nothing is lost when it goes.
    let mut ev = written("main", "e1", 2, 1);
    if let Event::Editor(super::EditorEvent::Written { key, .. }) = &mut ev {
        state
            .editors
            .file("main")
            .unwrap()
            .on_its_way()
            .unwrap()
            .0
            .clone_into(key);
    }
    let Event::Editor(ev) = ev else {
        panic!("editor event");
    };
    let panes = state.panes().to_vec();
    state.editors.apply(ev, &panes);
    let effects = pane_closed(&mut state);
    assert!(closes_workspace(&effects), "{effects:?}");
}
