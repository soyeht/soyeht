use super::{EditorFile, tests};
use soyeht_protocol::limits::EDITOR_EDIT_BYTES;

#[test]
fn paste_and_retype_refuse_text_whose_encoded_edit_exceeds_the_limit() {
    let mut state = tests::open(&["hi"], 1);
    let quoted = "\"".repeat(EDITOR_EDIT_BYTES * 2 / 3);
    assert!(quoted.len() < EDITOR_EDIT_BYTES);
    assert!(state.editor_paste("e1", &quoted).is_empty());
    assert!(state.problem.is_some());
    assert_eq!(tests::page_text(&state), ["hi"]);

    let file = state.editors.file_of_pane_mut("e1").unwrap();
    assert_eq!(file.retype(&quoted, (0, 0)), Err(EditorFile::TOO_LARGE));
    assert_eq!(tests::page_text(&state), ["hi"]);
}
