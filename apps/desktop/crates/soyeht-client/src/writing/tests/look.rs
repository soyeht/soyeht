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
