//! The slides of a presentation pane, as the engine's structure gives them.

use super::{Failure, WritingEvent, counts, document, open};
use crate::{
    Event,
    writing::{document::line_start, presentation::slide_at_line},
};
use serde_json::json;
use soyeht_protocol::{
    WritingStructureResult,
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
    state.apply(Event::Writing(WritingEvent::Failed(Failure::Structure {
        file_id: "f1".into(),
    })));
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
