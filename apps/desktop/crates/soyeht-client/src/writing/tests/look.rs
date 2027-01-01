//! The look of a document: its font, focus mode and width.

use super::*;

#[test]
fn a_look_that_another_window_changed_is_read_though_the_text_is_the_same() {
    let mut state = open(&["one two"]);
    let now = Instant::now();
    assert_eq!(counts(&state.writing_tick(now)), ["1"]);
    let look = |sidecar: &str| {
        event(
            EventName::WritingChanged,
            json!({"fileId": "f1", "paneId": "p1", "revision": "1", "sidecarRevision": sidecar}),
        )
    };
    // The answer on its way is of the look before the change.
    state.apply(look("2"));
    state.apply(structure(1, 2));
    assert!(state.writing_tick(now).is_empty());
    let later = now + state.writings.until_next_count(now).unwrap();
    assert_eq!(counts(&state.writing_tick(later)), ["1"]);
    let mut read = structure(1, 2);
    if let Event::Writing(WritingEvent::Structure(answer)) = &mut read {
        answer.document.sidecar_revision = "2".into();
    }
    state.apply(read);
    state.apply(look("1"));
    assert!(state.writing_tick(later).is_empty());
    assert_eq!(state.writings.until_next_count(later), None);
}

#[test]
fn stale_opened_does_not_roll_back_sidecar_revision() {
    let mut state = open(&["one two"]);
    let now = Instant::now();
    assert_eq!(counts(&state.writing_tick(now)), ["1"]);
    state.apply(structure(1, 2));
    // Another device updates the sidecar to revision 2 while an Open for revision 1 is in flight.
    state.apply(event(
        EventName::WritingChanged,
        json!({"fileId": "f1", "paneId": "p1", "revision": "1", "sidecarRevision": "2"}),
    ));
    let stale_open = Event::Writing(WritingEvent::Opened(Box::new(Opened {
        document: document(1, 1),
        pane: writing_pane(),
        viewport: viewport(1, &["one two"], 1),
    })));
    state.apply(stale_open);
    assert_eq!(
        state.writings.of_pane("p1").unwrap().doc.sidecar_revision,
        "2"
    );
    assert!(state.writing_tick(now).is_empty());
    let later = now + state.writings.until_next_count(now).unwrap();
    assert_eq!(counts(&state.writing_tick(later)), ["1"]);
}
