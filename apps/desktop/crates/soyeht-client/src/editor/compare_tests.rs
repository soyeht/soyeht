//! The read-only view of the disk text of a conflict, against the events the engine sends.

use super::{
    DiskView, EditorCommand, EditorEvent, Failure, PageRequest, commands,
    conflict_tests::{
        changed_on_disk, choose, conflict, connect_again, file, in_conflict, keep_of, view,
    },
    tests::{doc, page_text, read, sent, writes},
};
use crate::{Effect, Event, State};
use soyeht_protocol::{
    ErrorKind, FileConflictChoice, TextPosition, TextRange, WritingFormatKind,
    limits::EDITOR_VIEWPORT_LINES,
};

/// The reads of the disk text among `effects`.
fn disk_reads(effects: &[Effect]) -> Vec<PageRequest> {
    sent(effects)
        .iter()
        .filter_map(|command| match command {
            EditorCommand::ReadDisk(request) => Some(request.clone()),
            _ => None,
        })
        .collect()
}

/// What the view asks for as it is drawn: one read at a time, or nothing.
fn asked(state: &mut State) -> Vec<(u32, usize)> {
    disk_reads(&file(state).compare_sync())
        .iter()
        .map(|request| (request.from_line, request.lines as usize))
        .collect()
}

/// The read on its way, taken from what the view asks for.
fn ask(state: &mut State) -> PageRequest {
    let mut reads = disk_reads(&file(state).compare_sync());
    assert_eq!(reads.len(), 1, "{reads:?}");
    reads.remove(0)
}

/// The engine's answer to `request`: the lines `texts` of the disk text of version `disk`.
fn answer(request: &PageRequest, disk: u64, conflicted: bool, texts: &[&str]) -> Event {
    let page = read("main", "e1", 1, request.from_line, texts, 1);
    let Event::Editor(EditorEvent::Page(mut result)) = page else {
        unreachable!("a page");
    };
    result.file.conflicted = conflicted;
    result.file.disk_revision = disk.to_string();
    Event::Editor(EditorEvent::Disk {
        request: request.clone(),
        result,
    })
}

/// The read did not come; `None` when the engine refused it as past the end.
fn unread(request: &PageRequest, reason: Option<&str>) -> Event {
    Event::Editor(EditorEvent::Failed(Failure::Disk {
        request: request.clone(),
        reason: reason.map(str::to_owned),
    }))
}

fn disk(state: &State) -> Option<DiskView> {
    state.editors.file_of_pane("e1").unwrap().disk_view()
}

/// The first line and the lines of the page the view shows.
fn shown(state: &State) -> Option<(u32, Vec<String>)> {
    let (from, lines) = disk(state)?.page?;
    Some((from, lines.to_vec()))
}

/// A conflict with the view open on the first page, `texts`, and the text known to go on.
fn reading(texts: &[&str]) -> State {
    let mut state = in_conflict();
    file(&mut state).compare();
    let first = ask(&mut state);
    state.apply(answer(&first, 2, true, texts));
    let probe = ask(&mut state);
    state.apply(answer(&probe, 2, true, &["more"]));
    state
}

#[test]
fn the_disk_text_is_read_a_page_at_a_time_and_its_end_is_learned_from_a_refusal() {
    let mut state = in_conflict();
    assert!(disk(&state).is_none() && asked(&mut state).is_empty());
    file(&mut state).compare();
    let first = ask(&mut state);
    assert_eq!(
        (first.from_line, first.lines as usize),
        (0, EDITOR_VIEWPORT_LINES)
    );
    assert!(asked(&mut state).is_empty(), "one read at a time");
    state.apply(answer(&first, 2, true, &["theirs\r", "too"]));
    assert_eq!(
        shown(&state),
        Some((0, vec!["theirs".into(), "too".into()]))
    );
    assert_eq!(page_text(&state), ["mine"], "the draft stays where it is");
    let probe = ask(&mut state);
    assert_eq!((probe.from_line, probe.lines), (2, 1));
    state.apply(unread(&probe, None));
    let end = disk(&state).unwrap();
    assert!(!end.later && !end.earlier && end.failure.is_none());
    assert!(asked(&mut state).is_empty(), "nothing is left to ask");
}

#[test]
fn the_pages_after_and_before_are_read_one_in_place_of_the_other() {
    let mut state = reading(&["one", "two"]);
    assert!(disk(&state).unwrap().later);
    file(&mut state).later_disk_lines();
    let second = ask(&mut state);
    assert_eq!(second.from_line, 2);
    assert_eq!(shown(&state), None);
    state.apply(answer(&second, 2, true, &["three"]));
    assert_eq!(shown(&state), Some((2, vec!["three".into()])));
    assert!(disk(&state).unwrap().earlier);
    file(&mut state).earlier_disk_lines();
    assert_eq!(asked(&mut state), [(0, EDITOR_VIEWPORT_LINES)]);
}

#[test]
fn a_read_that_fails_is_said_and_asked_again_only_when_the_person_says_so() {
    let mut state = in_conflict();
    file(&mut state).compare();
    let first = ask(&mut state);
    state.apply(unread(&first, Some("no answer")));
    assert_eq!(disk(&state).unwrap().failure.as_deref(), Some("no answer"));
    assert!(asked(&mut state).is_empty());
    file(&mut state).retry_disk();
    assert_eq!(disk(&state).unwrap().failure, None);
    assert_eq!(asked(&mut state), [(0, EDITOR_VIEWPORT_LINES)]);
}

#[test]
fn a_disk_that_changes_while_it_is_shown_is_read_again_from_its_head() {
    let mut state = reading(&["old"]);
    file(&mut state).later_disk_lines();
    let second = ask(&mut state);
    state.apply(conflict(3));
    assert_eq!(shown(&state), None, "never an older text");
    state.apply(answer(&second, 2, true, &["old too"]));
    assert_eq!(shown(&state), None, "nor one answered late");
    let again = ask(&mut state);
    assert_eq!(again.from_line, 0);
    state.apply(answer(&again, 3, true, &["newer"]));
    assert_eq!(shown(&state), Some((0, vec!["newer".into()])));
    assert!(!disk(&state).unwrap().earlier);
}

#[test]
fn a_page_that_shows_a_newer_disk_than_any_notification_said_is_read_again() {
    let mut state = in_conflict();
    file(&mut state).compare();
    let first = ask(&mut state);
    state.apply(answer(&first, 3, true, &["newer"]));
    assert_eq!(view(&state).unwrap().shown.disk_revision, "3");
    assert_eq!(asked(&mut state), [(0, EDITOR_VIEWPORT_LINES)]);
}

#[test]
fn the_view_goes_when_the_conflict_ends_and_does_not_come_back_with_the_next() {
    let ends: [fn(&mut State); 3] = [
        |state| {
            state.apply(changed_on_disk(2));
        },
        |state| {
            let first = ask(state);
            state.apply(answer(&first, 2, false, &["mine"]));
        },
        |state| {
            connect_again(state, doc("main", "e1", 1, 1, false));
        },
    ];
    for end in ends {
        let mut state = in_conflict();
        file(&mut state).compare();
        end(&mut state);
        assert!(disk(&state).is_none());
        state.apply(conflict(3));
        assert!(disk(&state).is_none());
    }
}

#[test]
fn a_new_connection_reads_the_disk_text_again() {
    let mut state = reading(&["old"]);
    let mut again = doc("main", "e1", 1, 1, true);
    again["conflicted"] = serde_json::json!(true);
    connect_again(&mut state, again);
    assert_eq!(shown(&state), None);
    assert_eq!(asked(&mut state), [(0, EDITOR_VIEWPORT_LINES)]);
}

#[test]
fn a_choice_names_the_disk_text_on_screen_and_none_is_made_without_one() {
    let mut state = in_conflict();
    file(&mut state).compare();
    assert!(view(&state).unwrap().unread);
    assert!(choose(&mut state, FileConflictChoice::Disk).is_empty());
    let first = ask(&mut state);
    state.apply(answer(&first, 2, true, &["theirs"]));
    let read = view(&state).unwrap();
    assert!(read.comparing && !read.unread);
    let effects = choose(&mut state, FileConflictChoice::Draft);
    assert_eq!(
        sent(&effects),
        [keep_of(FileConflictChoice::Draft, "2", "1")]
    );
    assert!(disk(&state).is_none(), "the person is done reading");
}

#[test]
fn nothing_the_person_does_while_the_disk_text_is_shown_reaches_the_draft() {
    let mut state = reading(&["theirs"]);
    state.editors.select_all("e1");
    let mut effects = state.editors.insert("e1", "a");
    effects.extend(state.editors.delete("e1", true));
    effects.extend(state.editors.delete_word("e1", false));
    effects.extend(state.editors.paste("e1", "b").unwrap());
    effects.extend(state.editors.replay("e1", false));
    effects.extend(state.editors.replay("e1", true));
    let (copied, cut) = state.editors.cut("e1");
    effects.extend(cut);
    // What a writing pane's field and its format buttons call.
    effects.extend(file(&mut state).retype("typed", (5, 5)).unwrap());
    let start = TextPosition { line: 0, column: 0 };
    let end = TextPosition { line: 0, column: 4 };
    let range = TextRange { start, end };
    effects.extend(file(&mut state).format(range, WritingFormatKind::Bold));
    assert!(effects.is_empty());
    assert_eq!(copied, None);
    assert_eq!(page_text(&state), ["mine"]);
    file(&mut state).close_compare();
    assert_eq!(writes(&state.editors.insert("e1", "x")).len(), 1);
}

#[test]
fn only_a_read_past_the_head_refused_as_invalid_means_the_text_ends() {
    let request = |from_line| {
        EditorCommand::ReadDisk(PageRequest {
            file_id: "main".into(),
            from_line,
            lines: 1,
            attempt: 0,
        })
    };
    let invalid = crate::testing::refused(ErrorKind::InvalidParams);
    let Some(Event::Editor(EditorEvent::Failed(Failure::Disk { reason, .. }))) =
        commands::refused(&request(2), &invalid)
    else {
        panic!("not said to the view");
    };
    assert_eq!(reason, None);
    assert!(commands::refused(&request(0), &invalid).is_none());
    let gone = crate::testing::refused(ErrorKind::NotFound);
    assert!(commands::refused(&request(2), &gone).is_none());
    assert!(matches!(
        commands::failure(&request(2), "gone"),
        Some(Event::Editor(EditorEvent::Failed(Failure::Disk {
            reason: Some(_),
            ..
        })))
    ));
}
