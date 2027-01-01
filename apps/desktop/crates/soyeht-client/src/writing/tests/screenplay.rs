//! A screenplay's scenes and elements, as the engine tells them.

use super::*;

fn element(line: u32, kind: &str) -> Value {
    json!({
        "elementId": format!("e{line}"), "kind": kind, "startLine": line, "endLine": line,
        "text": ""
    })
}

const SCRIPT: [&str; 4] = ["INT. ROOM - DAY", "", "ANA", "Hello."];

/// A screenplay whose elements the engine has told.
fn screenplay() -> State {
    let mut state = open(&SCRIPT);
    state.writing_tick(Instant::now());
    state.apply(structure_of(
        1,
        3,
        json!([{
            "sceneId": "s0", "ordinal": 0, "heading": "INT. ROOM - DAY", "line": 0,
            "linkedBeatIds": []
        }]),
        json!([
            element(0, "scene_heading"),
            element(2, "character"),
            element(3, "dialogue")
        ]),
    ));
    state
}

#[test]
fn the_engine_tells_a_screenplay_its_scenes_and_the_element_of_each_line() {
    let state = screenplay();
    assert_eq!(state.writings.of_pane("p1").unwrap().scenes(), Some(1));
    assert_eq!(
        state.writings.kind_at("p1", 2),
        Some(ScreenplayElementKind::Character)
    );
    assert_eq!(state.writings.kind_at("p1", 1), None);
    let styles = state.writings.line_styles("p1", &SCRIPT.join("\n"));
    assert!(styles[0].bold && styles[3].inset);
    assert_eq!(styles[2].alignment, Alignment::Center);
}

#[test]
fn the_line_the_caret_is_on_takes_the_element_the_page_made_it() {
    let mut state = screenplay();
    // The caret is at the start of the fourth line, which is "Hello.".
    let caret = SCRIPT[..3].iter().map(|line| line.len() + 1).sum();
    state.screenplay_assume(
        "p1",
        &SCRIPT.join("\n"),
        caret,
        ScreenplayElementKind::Parenthetical,
    );
    assert_eq!(
        state.writings.kind_at("p1", 3),
        Some(ScreenplayElementKind::Parenthetical)
    );
    assert_eq!(
        state.writings.kind_at("p1", 2),
        Some(ScreenplayElementKind::Character)
    );
}

#[test]
fn the_lines_keep_their_element_while_the_person_types_and_the_engine_is_not_asked() {
    let mut state = screenplay();
    // A line is added above the dialogue: the dialogue is still the dialogue.
    let typed = "INT. ROOM - DAY\n\nANA\n(softly)\nHello.";
    state.writing_retype("p1", typed, (30, 30)).unwrap();
    assert_eq!(
        state.writings.kind_at("p1", 4),
        Some(ScreenplayElementKind::Dialogue)
    );
    assert_eq!(state.writings.kind_at("p1", 3), None);
}

#[test]
fn an_answer_for_a_text_that_has_moved_on_does_not_change_the_elements() {
    let mut state = screenplay();
    state
        .writing_retype("p1", "INT. ROOM - DAY\n\nANA\nHello.!", (28, 28))
        .unwrap();
    // The edit has not reached the engine: what it answers is about the text before it.
    state.apply(structure_of(1, 9, json!([]), json!([element(0, "action")])));
    assert_eq!(
        state.writings.kind_at("p1", 0),
        Some(ScreenplayElementKind::SceneHeading)
    );
    assert_eq!(
        state.writings.of_pane("p1").unwrap().scenes(),
        Some(0),
        "the count is still taken"
    );
}

#[test]
fn return_ends_the_line_of_the_element_the_caret_is_in() {
    let state = screenplay();
    let text = SCRIPT.join("\n");
    // At the end of the character: the dialogue comes next.
    let (edit, next) = state.screenplay_advance("p1", &text, 19, false).unwrap();
    assert_eq!(&text[edit.range.clone()], "ANA");
    assert_eq!(edit.replacement, "ANA\n\n");
    assert_eq!(next, ScreenplayElementKind::Dialogue);
    // Tab on a line that holds nothing seeds the element in place; a line the engine has not
    // named is action.
    let (edit, next) = state.screenplay_advance("p1", &text, 16, true).unwrap();
    assert_eq!((edit.range, edit.replacement.as_str()), (16..16, "@"));
    assert_eq!(next, ScreenplayElementKind::Character);
    assert!(state.screenplay_advance("p1", &text, 999, false).is_none());
}

#[test]
fn a_structure_that_arrived_during_a_refused_edit_is_asked_again_after_discard() {
    let mut state = open(&SCRIPT);
    let now = Instant::now();
    assert_eq!(counts(&state.writing_tick(now)), ["1"]);
    // An edit is in flight when the initial structure arrives, so elements are skipped.
    state
        .writing_retype("p1", "INT. ROOM - DAY\n\nANA\nHello.!", (28, 28))
        .unwrap();
    let elements = json!([
        element(0, "scene_heading"),
        element(2, "character"),
        element(3, "dialogue")
    ]);
    state.apply(structure_of(1, 3, json!([]), elements.clone()));
    assert_eq!(state.writings.kind_at("p1", 0), None);
    // The words are counted all the same: a person who never stops typing sees them grow.
    assert_eq!(state.writings.of_pane("p1").unwrap().words(), Some(3));
    // The edit is refused and the document returns to revision 1: structure is asked again.
    fail_write(&mut state, "f1", Unsent::Refused(Because::Other));
    state.apply(page(1, &SCRIPT));
    let later = now + Duration::from_millis(WRITING_COUNT_EVERY_MS);
    assert_eq!(counts(&state.writing_tick(later)), ["1"]);
    state.apply(structure_of(1, 3, json!([]), elements));
    assert_eq!(
        state.writings.kind_at("p1", 0),
        Some(ScreenplayElementKind::SceneHeading)
    );
}

/// Only the lines on the screen of a very long document are here: its structure is of the text all
/// the same, and is not asked for over and over.
#[test]
fn a_document_that_is_not_all_here_is_counted_once() {
    let mut state = open(&SCRIPT);
    state.apply(page_of(1, &SCRIPT, 5000));
    let now = Instant::now();
    assert_eq!(counts(&state.writing_tick(now)), ["1"]);
    state.apply(structure_of(1, 3, json!([]), json!([])));
    let later = now + Duration::from_millis(WRITING_COUNT_EVERY_MS);
    assert!(counts(&state.writing_tick(later)).is_empty());
}

#[test]
fn an_external_page_drops_assumed_kinds_while_local_edits_move_them() {
    let mut state = screenplay();
    // Line 1 is blank; Tab seeds `@` and assumes Character there.
    let typed = "INT. ROOM - DAY\n@\nANA\nHello.";
    state.writing_retype("p1", typed, (17, 17)).unwrap();
    state.screenplay_assume("p1", typed, 17, ScreenplayElementKind::Character);
    assert_eq!(
        state.writings.kind_at("p1", 1),
        Some(ScreenplayElementKind::Character)
    );
    // Inserting a line above moves the assumed kind down with its line.
    let shifted = "Opening.\nINT. ROOM - DAY\n@\nANA\nHello.";
    state.writing_retype("p1", shifted, (9, 9)).unwrap();
    assert_eq!(
        state.writings.kind_at("p1", 2),
        Some(ScreenplayElementKind::Character)
    );
    answer(&mut state, written(2, 4));
    answer(&mut state, written(3, 5));
    // Undo (a new page replacing the text) drops assumed kinds.
    state.apply(page(4, &SCRIPT));
    assert_eq!(
        state.writing_page_to_load("p1", shifted),
        Some((SCRIPT.join("\n"), false))
    );
    assert_eq!(state.writings.kind_at("p1", 1), None);
    assert_eq!(
        state.writings.kind_at("p1", 2),
        Some(ScreenplayElementKind::Character)
    );
    assert_eq!(
        state.writings.kind_at("p1", 3),
        Some(ScreenplayElementKind::Dialogue)
    );
}

#[test]
fn screenplay_undo_after_advance_leaves_collapsed_caret_and_appends_next_letter() {
    let mut state = screenplay();
    let text = SCRIPT.join("\n");
    let end_of_ana = "INT. ROOM - DAY\n\nANA".len();
    let (edit, _) = state
        .screenplay_advance("p1", &text, end_of_ana, false)
        .unwrap();
    let after = format!(
        "{}{}{}",
        &text[..edit.range.start],
        edit.replacement,
        &text[edit.range.end..]
    );
    let effects = state
        .writing_retype("p1", &after, (end_of_ana + 2, end_of_ana + 2))
        .unwrap();
    assert_eq!(sent_edits(&effects)[0].1[0].text, "\n\n");
    answer(&mut state, written(2, 6));
    assert_eq!(
        sent_replays(&state.writing_replay("p1", false)),
        [("2".into(), false)]
    );
    state.apply(replayed(3, 4, (2, 3)));
    state.apply(page(3, &SCRIPT));
    let file = state.editors.file_of_pane("p1").unwrap();
    assert!(file.selection.is_empty());
    assert_eq!(
        crate::writing::document::offset_of(&text, 0, &file.selection.head),
        end_of_ana
    );
}

#[test]
fn structure_before_page_does_not_misalign_screenplay_kinds() {
    let mut state = screenplay();
    // Remote edit inserts two lines at the top, moving file revision to 2 before page arrives.
    state.apply(Event::Writing(WritingEvent::Formatted(
        serde_json::from_value(file(2, 6, false)).unwrap(),
    )));
    let rev2_elements = json!([
        element(0, "action"),
        element(2, "scene_heading"),
        element(4, "character"),
        element(5, "dialogue")
    ]);
    // Structure for rev 2 arrives while page still holds rev 1's text.
    state.apply(structure_of(2, 5, json!([]), rev2_elements.clone()));
    let rev2 = ["Opening.", "", "INT. ROOM - DAY", "", "ANA", "Hello."];
    state.apply(page(2, &rev2));
    state.writing_page_to_load("p1", &SCRIPT.join("\n"));
    // Existing lines shifted once onto their new positions instead of double-shifting.
    assert_eq!(
        state.writings.kind_at("p1", 2),
        Some(ScreenplayElementKind::SceneHeading)
    );
    assert_eq!(
        state.writings.kind_at("p1", 4),
        Some(ScreenplayElementKind::Character)
    );
    assert_eq!(
        state.writings.kind_at("p1", 5),
        Some(ScreenplayElementKind::Dialogue)
    );
    // Because rev 2 was not settled, structure is fetched again once rev 2's page is loaded.
    let now = Instant::now();
    assert!(state.writing_tick(now).is_empty());
    let later = now + state.writings.until_next_count(now).unwrap();
    assert_eq!(counts(&state.writing_tick(later)), ["2"]);
    state.apply(structure_of(2, 5, json!([]), rev2_elements));
    assert_eq!(
        state.writings.kind_at("p1", 0),
        Some(ScreenplayElementKind::Action)
    );
}
