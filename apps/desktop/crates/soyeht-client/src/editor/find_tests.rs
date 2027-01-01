//! The find bar's search against what the engine answers, refuses and leaves unanswered.

use super::{
    Because, EditorCommand, EditorEvent, Unsent,
    conflict_tests::conflict,
    selection::Motion,
    tests::{
        caret, doc, open, open_full_page, page_text, read, saved, sent, snapshot, type_text,
        written,
    },
};
use crate::{
    Command, Effect, Error, Event, State,
    testing::{answer, fail_write, pane, refused},
};
use serde_json::json;
use soyeht_protocol::{ErrorKind, FileFindQuery, TextPosition, client_policy::EDITOR_EDITS_HELD};

/// A file of one line whose page has been read.
fn file() -> State {
    open(&["one two three two"], 1)
}

fn at(column: u32) -> TextPosition {
    TextPosition { line: 0, column }
}

fn search(state: &mut State, words: &str, forward: bool) -> Vec<Effect> {
    let query = FileFindQuery {
        text: words.into(),
        case_sensitive: false,
        whole_word: false,
        regex: false,
    };
    let file = state.editors.file_of_pane_mut("e1").unwrap();
    file.find(query, at(0), forward)
}

/// The search among what is sent: its number, words, start and direction.
fn asked(effects: &[Effect]) -> Option<(u64, String, TextPosition, bool)> {
    sent(effects).into_iter().find_map(|command| match command {
        EditorCommand::Find {
            seq,
            query,
            from,
            forward,
            ..
        } => Some((seq, query.text, from, forward)),
        _ => None,
    })
}

/// The engine's answer to the search of `effects`: match `index` of 2, three letters at `column`.
fn found(state: &mut State, effects: &[Effect], index: u32, column: u32) -> Vec<Effect> {
    found_on(state, effects, index, 0, column)
}

fn found_on(
    state: &mut State,
    effects: &[Effect],
    index: u32,
    line: u32,
    column: u32,
) -> Vec<Effect> {
    let (seq, ..) = asked(effects).expect("a search");
    let at = |column: u32| json!({"line": line, "column": column});
    state.apply(Event::Editor(EditorEvent::Found {
        seq,
        file_id: "main".into(),
        result: serde_json::from_value(json!({"revision": "1", "total": 2, "visible": [],
            "current": {"index": index, "range": {"start": at(column), "end": at(column + 3)}}}))
        .unwrap(),
    }))
}

/// The search of `effects` does not come through, for `error`.
fn fails(state: &mut State, effects: &[Effect], error: &Error) {
    let command = sent(effects)
        .into_iter()
        .find(|command| matches!(command, EditorCommand::Find { .. }))
        .expect("a search");
    let command = Command::Editor(command);
    assert!(command.failure_is_shown_in_place(error), "the bar says why");
    if let Some(event) = command.failure(error) {
        state.apply(event);
    }
}

/// What the bar has to show: the number of the match of how many, and why there is no count.
fn bar(state: &State) -> (Option<(u32, u32)>, Option<&str>) {
    let search = &state.editors.file_of_pane("e1").unwrap().search;
    let count = search
        .result
        .as_ref()
        .and_then(|result| Some((result.current.as_ref()?.index, result.total)));
    (count, search.problem.as_deref())
}

/// The next connection, with the file as the engine has it.
fn reconnect(state: &mut State) {
    let panes = vec![pane("e1", "w", "editor")];
    let files = vec![doc("main", "e1", 1, 1, false)];
    state.apply(Event::Connected(snapshot(panes, files)));
}

fn taken(state: &mut State, revision: u64) -> Vec<Effect> {
    answer(state, written("main", "e1", revision, 1))
}

/// A file whose search was answered: the first of two matches.
fn counted() -> State {
    let mut state = file();
    let first = search(&mut state, "two", true);
    found(&mut state, &first, 0, 4);
    assert_eq!(bar(&state), (Some((0, 2)), None));
    state
}

#[test]
fn a_search_that_fails_takes_the_older_count_down_and_says_why() {
    for error in [
        refused(ErrorKind::InvalidParams),
        Error::Timeout(soyeht_protocol::method::FILE_FIND.into()),
        Error::Busy,
    ] {
        let mut state = counted();
        let second = search(&mut state, "tw(", true);
        fails(&mut state, &second, &error);
        assert_eq!(bar(&state), (None, Some(error.to_string().as_str())));
        // The next answer takes the reason down.
        let third = search(&mut state, "two", true);
        found(&mut state, &third, 1, 14);
        assert_eq!(bar(&state), (Some((1, 2)), None));
    }
}

#[test]
fn a_failure_of_an_older_search_says_nothing_of_the_newer_one() {
    let mut state = file();
    let first = search(&mut state, "t", true);
    let second = search(&mut state, "two", true);
    fails(&mut state, &first, &refused(ErrorKind::InvalidParams));
    assert_eq!(bar(&state), (None, None));
    found(&mut state, &second, 0, 4);
    assert_eq!(bar(&state), (Some((0, 2)), None));
}

#[test]
fn words_typed_while_edits_are_on_their_way_are_searched_once_the_engine_has_them() {
    let mut state = file();
    let first = search(&mut state, "two", true);
    found(&mut state, &first, 0, 4);
    type_text(&mut state, "x");
    assert_eq!(asked(&search(&mut state, "three", true)), None);
    // The count of the older words is not left beside these.
    assert_eq!(bar(&state), (None, None));
    let effects = taken(&mut state, 2);
    let (_, words, from, forward) = asked(&effects).expect("searched once the edit is in");
    assert_eq!((words.as_str(), from, forward), ("three", at(0), true));
    found(&mut state, &effects, 0, 8);
    let file = state.editors.file_of_pane("e1").unwrap();
    assert_eq!(file.selection.range().start, at(8));
}

#[test]
fn a_search_that_waits_for_edits_the_engine_refuses_says_why_there_is_no_count() {
    let mut state = file();
    type_text(&mut state, "x");
    assert_eq!(asked(&search(&mut state, "two", true)), None);
    let effects = fail_write(&mut state, "main", Unsent::Refused(Because::Other));
    assert_eq!(asked(&effects), None);
    assert_eq!(bar(&state), (None, Some(EDITOR_EDITS_HELD)));
    // Tried again and taken: it is searched.
    state.editors.file_of_pane_mut("e1").unwrap().try_again();
    let effects = taken(&mut state, 2);
    assert!(asked(&effects).is_some(), "{effects:?}");
}

#[test]
fn a_search_on_its_way_when_the_file_changes_still_goes_to_its_match() {
    let mut state = file();
    let first = search(&mut state, "two", true);
    // Somebody else's change: the page is read again and the search asked again.
    let again = state.apply(read("main", "e1", 2, 0, &["one two three two"], 1));
    // The answer about the older text is not taken.
    found(&mut state, &first, 0, 4);
    assert_eq!(bar(&state), (None, None));
    assert_eq!(caret(&state), at(0));
    found(&mut state, &again, 0, 4);
    assert_eq!(caret(&state), at(7));
}

#[test]
fn a_search_on_its_way_when_the_person_types_counts_and_leaves_the_caret() {
    let mut state = file();
    let first = search(&mut state, "two", true);
    type_text(&mut state, "x");
    let typed_at = caret(&state);
    // About the text before the edit: neither its count nor its refusal is taken.
    found(&mut state, &first, 0, 4);
    assert_eq!(bar(&state), (None, None));
    fails(&mut state, &first, &refused(ErrorKind::StaleVersion));
    assert_eq!(bar(&state), (None, None));
    assert_eq!(caret(&state), typed_at);
    let again = taken(&mut state, 2);
    found(&mut state, &again, 0, 5);
    assert_eq!(bar(&state), (Some((0, 2)), None));
    assert_eq!(caret(&state), typed_at);
    let file = state.editors.file_of_pane("e1").unwrap();
    assert_eq!(file.selected_text(), None);
    assert_eq!(page_text(&state), ["xone two three two"]);
}

#[test]
fn a_search_on_its_way_when_the_person_undoes_counts_and_leaves_the_caret() {
    let mut state = file();
    let first = search(&mut state, "two", true);
    state.editors.replay("e1", false);
    found(&mut state, &first, 0, 4);
    assert_eq!(bar(&state), (Some((0, 2)), None));
    assert_eq!(caret(&state), at(0));
}

#[test]
fn what_comes_for_a_search_after_its_bar_closed_is_not_taken() {
    let mut state = file();
    let first = search(&mut state, "two", true);
    state.editors.file_of_pane_mut("e1").unwrap().stop_search();
    found(&mut state, &first, 0, 4);
    assert_eq!(bar(&state), (None, None));
    assert_eq!(caret(&state), at(0));
    fails(&mut state, &first, &refused(ErrorKind::InvalidParams));
    assert_eq!(bar(&state), (None, None));
}

#[test]
fn a_search_on_its_way_when_the_connection_ends_says_so_and_goes_nowhere() {
    let mut state = file();
    let first = search(&mut state, "two", true);
    state.editors.connection_lost();
    let gone = Error::Disconnected.to_string();
    assert_eq!(bar(&state), (None, Some(gone.as_str())));
    // A late answer or failure for that request while offline does not replace the disconnect.
    found(&mut state, &first, 0, 4);
    assert_eq!(bar(&state), (None, Some(gone.as_str())));
    assert_eq!(caret(&state), at(0));
    fails(
        &mut state,
        &first,
        &Error::Timeout(soyeht_protocol::method::FILE_FIND.into()),
    );
    assert_eq!(bar(&state), (None, Some(gone.as_str())));
    reconnect(&mut state);
    assert_eq!(bar(&state), (None, None));
    let again = state.apply(read("main", "e1", 1, 0, &["one two three two"], 1));
    found(&mut state, &first, 0, 4);
    found(&mut state, &again, 0, 4);
    // Nothing moved, and it is counted.
    assert_eq!(caret(&state), at(0));
    assert_eq!(bar(&state), (Some((0, 2)), None));
}

#[test]
fn a_recount_on_its_way_when_the_connection_ends_says_so() {
    let mut state = counted();
    type_text(&mut state, "x");
    let again = taken(&mut state, 2);
    state.editors.connection_lost();
    found(&mut state, &again, 0, 5);
    let gone = Error::Disconnected.to_string();
    assert_eq!(bar(&state), (None, Some(gone.as_str())));
}

#[test]
fn a_count_made_again_after_stepping_back_stays_on_its_match() {
    let mut state = file();
    let back = search(&mut state, "two", false);
    found(&mut state, &back, 1, 14);
    type_text(&mut state, "x");
    let again = taken(&mut state, 2);
    let (_, _, from, forward) = asked(&again).expect("counted again");
    // Looking back from the match would give the one before it.
    assert_eq!((from, forward), (at(14), true));
}

#[test]
fn a_search_that_waits_for_edits_the_engine_is_not_taking_says_they_are_held() {
    let mut state = file();
    type_text(&mut state, "x");
    let caret_before = caret(&state);
    assert_eq!(asked(&search(&mut state, "two", true)), None);
    assert_eq!(bar(&state), (None, None));
    fail_write(&mut state, "main", Unsent::Late);
    assert_eq!(bar(&state), (None, Some(EDITOR_EDITS_HELD)));
    // And so does a search asked for while they are held.
    assert_eq!(asked(&search(&mut state, "three", true)), None);
    assert_eq!(bar(&state), (None, Some(EDITOR_EDITS_HELD)));
    let effects = taken(&mut state, 2);
    found(&mut state, &effects, 0, 8);
    assert_eq!(bar(&state), (Some((0, 2)), None));
    // No jump seconds after it was asked.
    assert_eq!(caret(&state), caret_before);
}

#[test]
fn without_a_connection_the_bar_says_so_and_counts_again_on_the_next() {
    let gone = Error::Disconnected.to_string();
    let mut state = file();
    type_text(&mut state, "x");
    search(&mut state, "two", true);
    state.editors.connection_lost();
    assert_eq!(bar(&state), (None, Some(gone.as_str())));
    assert_eq!(asked(&search(&mut state, "three", true)), None);
    assert_eq!(bar(&state), (None, Some(gone.as_str())));
    reconnect(&mut state);
    // Nothing is left to say of the connection that ended, before the count comes.
    assert_eq!(bar(&state), (None, None));
    let effects = taken(&mut state, 2);
    let effects = if asked(&effects).is_some() {
        effects
    } else {
        state.apply(read("main", "e1", 2, 0, &["xone two three two"], 1))
    };
    let typed_at = caret(&state);
    found(&mut state, &effects, 0, 9);
    assert_eq!(bar(&state), (Some((0, 2)), None));
    // Nothing was left on its way, so the count moves nothing.
    assert_eq!(caret(&state), typed_at);
}

#[test]
fn a_search_the_file_changed_under_says_so_until_it_is_counted_again() {
    let mut state = file();
    let first = search(&mut state, "two", true);
    let stale = refused(ErrorKind::StaleVersion);
    fails(&mut state, &first, &stale);
    assert_eq!(bar(&state), (None, Some(stale.to_string().as_str())));
    let again = state.apply(read("main", "e1", 2, 0, &["one two three two"], 1));
    found(&mut state, &again, 0, 4);
    assert_eq!(bar(&state), (Some((0, 2)), None));
    assert_eq!(caret(&state), at(0), "a count moves nothing");
}

fn pending(state: &State) -> Option<u64> {
    state.editors.file_of_pane("e1").unwrap().search.pending()
}

fn waited(state: &mut State, seq: u64) -> bool {
    state
        .editors
        .file_of_pane_mut("e1")
        .unwrap()
        .search_waited(seq)
}

fn is_waiting(state: &State) -> bool {
    state.editors.file_of_pane("e1").unwrap().search.waiting
}

#[test]
fn a_search_without_an_answer_waits_and_replaces_the_older_count() {
    let mut state = counted();
    let second = search(&mut state, "three", true);
    let seq = pending(&state).expect("waiting for an answer");
    assert!(waited(&mut state, seq));
    assert!(is_waiting(&state));
    assert_eq!(bar(&state), (None, None));
    // A late answer takes the words down and still selects its match.
    found(&mut state, &second, 0, 8);
    assert!(!is_waiting(&state));
    assert_eq!(bar(&state), (Some((0, 2)), None));
    assert_eq!(caret(&state), at(11));
    // A timeout replaces the wait with the failure.
    let third = search(&mut state, "two", true);
    let seq = pending(&state).expect("waiting for an answer");
    assert!(waited(&mut state, seq));
    let timeout = Error::Timeout(soyeht_protocol::method::FILE_FIND.into());
    fails(&mut state, &third, &timeout);
    assert!(!is_waiting(&state));
    assert_eq!(bar(&state), (None, Some(timeout.to_string().as_str())));
}

#[test]
fn an_answer_or_failure_before_the_wait_makes_the_timer_say_nothing() {
    let mut state = file();
    let first = search(&mut state, "two", true);
    let seq = pending(&state).unwrap();
    found(&mut state, &first, 0, 4);
    assert!(!waited(&mut state, seq));
    assert!(!is_waiting(&state));
    assert_eq!(bar(&state), (Some((0, 2)), None));
    let second = search(&mut state, "tw(", true);
    let seq = pending(&state).unwrap();
    fails(&mut state, &second, &refused(ErrorKind::InvalidParams));
    assert!(!waited(&mut state, seq));
    assert!(!is_waiting(&state));
}

#[test]
fn an_old_timer_says_nothing_about_a_newer_search() {
    let mut state = file();
    search(&mut state, "t", true);
    let first_seq = pending(&state).unwrap();
    search(&mut state, "two", true);
    let second_seq = pending(&state).unwrap();
    assert_ne!(first_seq, second_seq);
    assert!(!waited(&mut state, first_seq));
    assert!(!is_waiting(&state));
    assert!(waited(&mut state, second_seq));
    assert!(is_waiting(&state));
}

#[test]
fn closing_the_bar_makes_an_old_timer_say_nothing() {
    let mut state = file();
    search(&mut state, "two", true);
    let seq = pending(&state).unwrap();
    state.editors.file_of_pane_mut("e1").unwrap().stop_search();
    assert!(!waited(&mut state, seq));
    assert!(!is_waiting(&state));
    assert_eq!(bar(&state), (None, None));
}

#[test]
fn a_search_waiting_for_edits_waits_and_still_selects_its_match() {
    let mut state = file();
    type_text(&mut state, "x");
    assert_eq!(asked(&search(&mut state, "three", true)), None);
    let seq = pending(&state).expect("waiting on edits");
    assert!(waited(&mut state, seq));
    assert!(is_waiting(&state));
    assert_eq!(bar(&state), (None, None));
    let effects = taken(&mut state, 2);
    assert!(!is_waiting(&state));
    found(&mut state, &effects, 0, 9);
    assert_eq!(bar(&state), (Some((0, 2)), None));
    let file = state.editors.file_of_pane("e1").unwrap();
    assert_eq!(file.selection.range().start, at(9));
    assert_eq!(caret(&state), at(12));
}

#[test]
fn moving_clicking_or_typing_during_a_jump_keeps_the_caret_from_a_search() {
    let mut state = file();
    let first = search(&mut state, "two", true);
    state.editors.click("e1", at(1), false);
    found(&mut state, &first, 0, 4);
    assert_eq!(bar(&state), (Some((0, 2)), None));
    assert_eq!(caret(&state), at(1));

    let mut state = open(&[") two"], 1);
    let first = search(&mut state, "two", true);
    type_text(&mut state, ")");
    assert_eq!(caret(&state), at(1));
    found(&mut state, &first, 0, 2);
    assert_eq!(caret(&state), at(1));

    let mut state = open_full_page();
    let first = search(&mut state, "l3000", true);
    state.editors.motion("e1", Motion::DocumentEnd, false);
    type_text(&mut state, "hi");
    assert!(sent(&found_on(&mut state, &first, 0, 3000, 0)).is_empty());
    let texts: Vec<String> = (4499..5000).map(|line| format!("l{line}")).collect();
    let refs: Vec<&str> = texts.iter().map(String::as_str).collect();
    state.apply(read("main", "e1", 1, 4499, &refs, 5000));
    assert_eq!(
        caret(&state),
        TextPosition {
            line: 4999,
            column: 7
        }
    );
    assert_eq!(page_text(&state).last().unwrap(), "l4999hi");
}

#[test]
fn a_stale_search_between_an_external_change_and_its_page_is_ignored() {
    let mut state = file();
    let first = search(&mut state, "two", true);
    state.apply(saved("main", "e1", 2, 1));
    // Stale answer from revision 1 arrives before the reloaded page.
    found(&mut state, &first, 0, 4);
    assert_eq!(bar(&state), (None, None));
    assert_eq!(caret(&state), at(0));
    let again = state.apply(read("main", "e1", 2, 0, &["one two three two"], 1));
    found(&mut state, &again, 1, 14);
    assert_eq!(bar(&state), (Some((1, 2)), None));
    assert_eq!(caret(&state), at(17));
    // The page does not come: the bar says why, and waits no longer.
    search(&mut state, "three", true);
    let reading = state.apply(saved("main", "e1", 3, 1));
    let refused = sent(&reading)
        .into_iter()
        .find_map(|command| match command {
            EditorCommand::Read { .. } => Command::Editor(command).failure(&Error::Busy),
            _ => None,
        });
    state.apply(refused.expect("the page is asked for"));
    let bar = state.editors.file_of_pane("e1").unwrap();
    assert!(bar.search.problem.is_some() && bar.search.pending().is_none());
}

#[test]
fn editing_offline_or_a_conflict_while_searching_reports_the_held_search() {
    let mut state = counted();
    state.editors.connection_lost();
    type_text(&mut state, "x");
    let gone = Error::Disconnected.to_string();
    assert_eq!(bar(&state), (None, Some(gone.as_str())));

    let mut state = file();
    type_text(&mut state, "x");
    assert_eq!(asked(&search(&mut state, "two", true)), None);
    state.apply(conflict(2));
    assert_eq!(bar(&state), (None, Some(EDITOR_EDITS_HELD)));
}
