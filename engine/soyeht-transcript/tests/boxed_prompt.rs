//! The input line a program draws in a box, against the screens of the real program
//! (`tests/fixtures/opencode/prompts/`), each with the place its cursor had there.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use soyeht_transcript::{ShownPrompt, prompt};
use std::{fs, path::Path};

type Cursor = Option<(u16, u16)>;

fn shown() -> &'static ShownPrompt {
    prompt("registry.opencode").unwrap().shown.unwrap()
}

fn screen(name: &str) -> Vec<String> {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/opencode/prompts");
    let text = fs::read_to_string(folder.join(format!("{name}.txt"))).unwrap();
    text.lines().map(str::to_owned).collect()
}

fn opened(rows: &[String], cursor: Cursor) -> Vec<String> {
    let boxed = shown().boxed.as_ref().unwrap();
    boxed.opened(rows, shown().mark, cursor)
}

/// Whether a message may be pasted, whether the line is empty, and whether a turn runs.
fn read(name: &str, cursor: Cursor) -> (bool, bool, bool) {
    let rows = opened(&screen(name), cursor);
    (
        shown().takes(&rows),
        shown().bare(&rows),
        shown().works(&rows),
    )
}

#[test]
fn the_line_is_read_out_of_its_box() {
    let (empty, draft) = ((true, true, false), (true, false, false));
    for (name, cursor, expected) in [
        ("start", (21, 26), empty),
        ("start-draft", (21, 42), draft),
        ("pasted", (22, 34), draft),
        ("pasted-long", (21, 44), draft),
        ("after-turn", (34, 5), empty),
        ("refused", (34, 5), empty),
        ("working", (34, 5), (true, true, true)),
        ("working-draft", (34, 20), (true, false, true)),
    ] {
        assert_eq!(read(name, Some(cursor)), expected, "{name}");
    }
    let rows = opened(&screen("pasted"), Some((22, 34)));
    assert_eq!(rows[..2], ["❯ [Rig → You · m:ABCD]", "  one line"]);
    assert!(shown().holds(&rows, "[Rig → You · m:ABCD]\none line"));
    // What the message says is not what the program says of its turn.
    let message = "[Rig → You · m:ABCD]\nwhat is\n\nesc interrupt";
    let mut rows = rows;
    let said = ["  what is", "", "  esc interrupt"].map(str::to_owned);
    rows.splice(1..2, said);
    assert!(shown().holds(&rows, message));
    assert!(!shown().works_holding(&rows, message));
    // A turn at work is seen before the message is in the line and with it there, drawn or not.
    let empty = opened(&screen("working"), Some((34, 5)));
    assert!(shown().works_holding(&empty, message));
    let footer = empty.last().unwrap().clone();
    rows.push(footer.clone());
    assert!(shown().works_holding(&rows, message));
    let twice = "as esc interrupt and then esc interrupt";
    let wrapped = ["❯ [Rig]", "  as esc interrupt and", "  then esc interrupt"].map(str::to_owned);
    assert!(!shown().works_holding(&wrapped, &format!("[Rig]\n{twice}")));
    let collapsed = ["❯ [Pasted ~4 lines]".to_owned(), String::new(), footer];
    assert!(shown().works_holding(&collapsed, message));
}

/// A menu leaves the empty line on the screen and takes the keys, a list over the line takes the
/// Enter, a shell line would run the message, and a question has no line.
#[test]
fn what_takes_the_keys_from_the_line_is_told_from_it() {
    for (name, cursor) in [
        ("command-menu", Some((13, 34))),
        ("slash-list", Some((34, 6))),
        ("file-list", Some((34, 6))),
        ("shell-mode", Some((34, 5))),
        ("question", None),
        ("after-turn", None),
        // The cursor beside the box, and in a message sent before.
        ("after-turn", Some((34, 1))),
        ("after-turn", Some((3, 5))),
    ] {
        let (takes, bare, _) = read(name, cursor);
        assert!(!takes && !bare, "{name} {cursor:?}");
    }
}

/// What a wide screen shows beside the box is not in the line.
#[test]
fn a_column_beside_the_box_is_not_the_line() {
    let beside = |row: String| format!("{row:<119} │ Context 2%");
    let rows: Vec<String> = screen("after-turn").into_iter().map(beside).collect();
    let rows = opened(&rows, Some((34, 5)));
    assert_eq!(rows[0], "❯");
    assert!(shown().takes(&rows));
}
