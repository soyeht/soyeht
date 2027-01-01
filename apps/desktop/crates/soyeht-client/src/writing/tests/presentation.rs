//! The slides of a presentation pane, as the engine's structure gives them.

use super::{
    Failure, WritingEvent, counts, document, empty, file, made_elsewhere, open, page, writing_pane,
};
use crate::{
    Event, Snapshot, State,
    testing::workspace,
    writing::{document::line_start, presentation::slide_at_line},
};
use serde_json::json;
use soyeht_protocol::{
    WritingKind, WritingStructureResult,
    client_policy::{WRITING_COUNT_EVERY_MS, WRITING_COUNT_STILL_MS},
};
use std::time::{Duration, Instant};

fn structure_with_slides(revision: u64) -> Event {
    Event::Writing(WritingEvent::Structure(Box::new(
        serde_json::from_value::<WritingStructureResult>(json!({
            "document": serde_json::to_value(document(revision, 3)).unwrap(),
            "slides": [
                {"index": 0, "startLine": 0, "endLine": 1, "heading": "One", "notes": "",
                 "imagePaths": []},
                {"index": 1, "startLine": 2, "endLine": 3, "heading": "Two", "notes": "Say it",
                 "imagePaths": ["a.png"]}
            ],
            "scenes": [], "elements": [], "variants": [], "beats": [],
            "wordCount": 2, "truncated": false
        }))
        .unwrap(),
    )))
}

fn no_structure(past_limits: bool) -> Event {
    Event::Writing(WritingEvent::Failed(Failure::Structure {
        file_id: "f1".into(),
        past_limits,
    }))
}

#[test]
fn the_slides_come_with_the_count_and_only_after_it() {
    let mut state = open(&["# One", "---", "# Two"]);
    assert!(state.writings.of_pane("p1").unwrap().slides().is_none());
    state.apply(structure_with_slides(1));
    let slides = state.writings.of_pane("p1").unwrap().slides().unwrap();
    assert_eq!(slides.len(), 2);
    assert_eq!(slides[1].heading, "Two");
    assert_eq!(slides[1].image_paths, ["a.png"]);
}

#[test]
fn slide_ranges_follow_added_and_removed_lines_before_structure_returns() {
    let mut state = open(&["# One", "---", "# Two"]);
    state.apply(structure_with_slides(1));
    // Adding two lines in slide 1 shifts slide 2 down by two lines.
    let expanded = "# One\na\nb\n---\n# Two";
    state.writing_retype("p1", expanded, (9, 9)).unwrap();
    let slides = state.writing_slides("p1");
    assert_eq!((slides[0].start_line, slides[0].end_line), (0, 3));
    assert_eq!((slides[1].start_line, slides[1].end_line), (4, 5));
    assert_eq!(
        &expanded[line_start(expanded, slides[1].start_line)..],
        "# Two"
    );
    assert_eq!(slide_at_line(&slides, 4), Some(1));
    // A count of the text before them is late, and moves no slide back.
    state.apply(structure_with_slides(1));
    assert_eq!(state.writing_slides("p1"), slides);
    // Removing those two lines shifts slide 2 back up.
    let original = "# One\n---\n# Two";
    state.writing_retype("p1", original, (5, 5)).unwrap();
    let slides = state.writing_slides("p1");
    assert_eq!((slides[0].start_line, slides[0].end_line), (0, 1));
    assert_eq!((slides[1].start_line, slides[1].end_line), (2, 3));
    assert_eq!(
        &original[line_start(original, slides[1].start_line)..],
        "# Two"
    );
}

#[test]
fn an_initial_structure_failure_retries_with_backoff_without_an_edit() {
    let mut state = open(&["# One", "---", "# Two"]);
    let now = Instant::now();
    assert_eq!(counts(&state.writing_tick(now)), ["1"]);
    state.apply(no_structure(false));
    let wait = state.writings.until_next_count(now).unwrap();
    assert!(wait > Duration::from_millis(WRITING_COUNT_EVERY_MS + WRITING_COUNT_STILL_MS));
    assert!(
        state
            .writing_tick(now + wait - Duration::from_millis(1))
            .is_empty()
    );
    assert_eq!(counts(&state.writing_tick(now + wait)), ["1"]);
    state.apply(structure_with_slides(1));
    assert_eq!(state.writing_slides("p1").len(), 2);
}

#[test]
fn structure_before_page_does_not_double_shift_slides_or_count_before_page() {
    // Path B: a newly created document with no page yet is not counted until its page arrives.
    let mut fresh = empty();
    fresh.apply(made_elsewhere());
    let now = Instant::now();
    assert!(counts(&fresh.writing_tick(now)).is_empty());
    fresh.apply(page(1, &["# One", "---", "# Two"]));
    assert_eq!(counts(&fresh.writing_tick(now)), ["1"]);

    // Path A: remote edit advances file revision to 2 while page is still at revision 1.
    let mut state = open(&["# One", "---", "# Two"]);
    state.apply(structure_with_slides(1));
    state.apply(Event::Writing(WritingEvent::Formatted(
        serde_json::from_value(file(2, 6, false)).unwrap(),
    )));
    // Do not ask for structure while the page is still behind.
    let later = now + Duration::from_millis(WRITING_COUNT_EVERY_MS * 2);
    assert!(counts(&state.writing_tick(later)).is_empty());
    // Even if rev 2's structure arrives early, it must not settle on rev 1's text.
    let rev2_slides = Event::Writing(WritingEvent::Structure(Box::new(
        serde_json::from_value::<WritingStructureResult>(json!({
            "document": serde_json::to_value(document(2, 6)).unwrap(),
            "slides": [
                {"index": 0, "startLine": 3, "endLine": 4, "heading": "One", "notes": "",
                 "imagePaths": []},
                {"index": 1, "startLine": 5, "endLine": 6, "heading": "Two", "notes": "",
                 "imagePaths": []}
            ],
            "scenes": [], "elements": [], "variants": [], "beats": [],
            "wordCount": 5, "truncated": false
        }))
        .unwrap(),
    )));
    state.apply(rev2_slides);
    state.apply(page(2, &["a", "b", "c", "# One", "---", "# Two"]));
    state.writing_page_to_load("p1", "# One\n---\n# Two");
    // Slides shifted once (not twice: slide 1 is at line 5, not line 8), and rev 2 is due again.
    assert_eq!(state.writing_slides("p1")[1].start_line, 5);
    let refetch = later + Duration::from_millis(WRITING_COUNT_EVERY_MS);
    assert_eq!(counts(&state.writing_tick(refetch)), ["2"]);
}

#[test]
fn past_limits_structure_stops_retrying_and_reports_notice() {
    let mut state = State::default();
    let mut doc = document(1, 3);
    doc.kind = WritingKind::Presentation;
    let mut pane = writing_pane();
    pane.writing_kind = Some(WritingKind::Presentation);
    state.apply(Event::Connected(Snapshot {
        workspaces: vec![workspace("w")],
        panes: vec![pane],
        files: vec![serde_json::from_value(file(1, 3, false)).unwrap()],
        writing: vec![doc],
        ..Snapshot::default()
    }));
    state.apply(page(1, &["# One", "---", "# Two"]));
    let now = Instant::now();
    assert_eq!(counts(&state.writing_tick(now)), ["1"]);
    state.apply(no_structure(true));
    assert_eq!(state.writings.until_next_count(now), None);
    let later = now + Duration::from_secs(60);
    assert!(counts(&state.writing_tick(later)).is_empty());
    let shown = state.writings.of_pane("p1").unwrap();
    assert!(shown.blocks_body());
    assert!(
        shown
            .past_limits_notice()
            .unwrap()
            .contains("too long to show")
    );

    // Once counted, hitting limits later keeps the body open with the "to open again" notice.
    let mut ok = structure_with_slides(1);
    if let Event::Writing(WritingEvent::Structure(answer)) = &mut ok {
        answer.document.kind = WritingKind::Presentation;
    }
    state.apply(ok);
    assert!(
        state
            .writings
            .of_pane("p1")
            .unwrap()
            .past_limits_notice()
            .is_none()
    );
    state.apply(no_structure(true));
    let grown = state.writings.of_pane("p1").unwrap();
    assert!(!grown.blocks_body());
    assert!(
        grown
            .past_limits_notice()
            .unwrap()
            .contains("too long to open again")
    );
}
