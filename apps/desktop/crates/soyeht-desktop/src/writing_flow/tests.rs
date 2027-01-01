use crate::{
    shortcuts,
    workbench::{Workbench, machines::testing},
};
use gpui::{Entity, TestAppContext, VisualTestContext};
use serde_json::json;
use soyeht_client::{
    Command, Event, Snapshot,
    editor::{Because, EditorCommand, EditorEvent, Failure, Unsent},
    writing::{
        Command as WritingCommand, Failure as WritingFailure, WritingEvent, presentation::ShowInput,
    },
};
use soyeht_protocol::{PaneMode, ScreenplayElementKind, WritingFormatKind, WritingSection};

/// The engine refused a change of file `f`: it changed on the disk.
pub(crate) fn refused_write() -> Event {
    Event::Editor(EditorEvent::Failed(Failure::Write {
        file_id: "f".into(),
        send: 1,
        why: Unsent::Refused(Because::FileChanged),
        reason: "No.".into(),
    }))
}

fn file_json(path: &str, lines: u32) -> serde_json::Value {
    file_at(path, 1, lines)
}

fn file_at(path: &str, revision: u64, lines: u32) -> serde_json::Value {
    json!({
        "fileId": "f", "paneId": "t", "workspaceId": "w", "path": path,
        "language": "markdown", "revision": revision.to_string(), "diskRevision": "1",
        "lineCount": lines, "byteCount": "2", "dirty": false, "conflicted": false,
        "watching": true
    })
}

fn text_page(revision: u64, lines: &[&str]) -> Event {
    page_of(
        &file_at("texts/essay.md", revision, lines.len() as u32),
        lines,
    )
}

/// The page of `doc_file` that shows `lines`, its first ones.
fn page_of(doc_file: &serde_json::Value, lines: &[&str]) -> Event {
    let page_lines: Vec<serde_json::Value> = lines
        .iter()
        .enumerate()
        .map(|(at, text)| json!({ "line": at, "text": text, "highlights": [] }))
        .collect();
    Event::Editor(EditorEvent::Page(Box::new(testing::typed(json!({
        "file": doc_file, "source": "buffer",
        "fromLine": 0, "toLine": lines.len(), "lines": page_lines
    })))))
}

fn replayed(revision: u64, applied: bool, cursor: Option<(u32, u32)>) -> Event {
    let doc_file = file_at("texts/essay.md", revision, 1);
    let cursor = cursor.map(|(line, column)| json!({"line": line, "column": column}));
    Event::Editor(EditorEvent::Replayed {
        file_id: "f".into(),
        result: Box::new(testing::typed(json!({
            "file": doc_file, "applied": applied, "changedLines": [0], "cursor": cursor
        }))),
    })
}

/// A window with a writing pane `t` of `kind` (`"text"`, `"screenplay"`, `"presentation"`)
/// showing `lines`, its field with the keyboard.
fn open_writing<'a>(
    cx: &'a mut TestAppContext,
    kind: &str,
    lines: &[&str],
    total_lines: u32,
    with_other_pane: bool,
) -> (Entity<Workbench>, &'a mut VisualTestContext) {
    let (section, path) = match kind {
        "screenplay" => ("screenplays", "screenplays/script.fountain"),
        "presentation" => ("presentations", "presentations/deck.md"),
        _ => ("texts", "texts/essay.md"),
    };
    let doc_file = file_json(path, total_lines);
    let workbench = testing::window(cx, false);
    workbench.update(cx, |this, cx| {
        let mut snapshot = testing::snapshot("writing");
        snapshot.panes[0].writing_kind = Some(testing::typed(json!(kind)));
        if with_other_pane {
            let mut other = snapshot.panes[0].clone();
            other.pane_id = "other".into();
            other.mode = PaneMode::Terminal;
            other.writing_kind = None;
            snapshot.panes.push(other);
        }
        let connected = Event::Connected(Snapshot {
            files: vec![testing::typed(doc_file.clone())],
            writing: vec![testing::typed(json!({
                "file": doc_file, "kind": kind, "section": section, "sidecarRevision": "1",
                "font": "reading_serif", "focusMode": false, "fullWidth": false
            }))],
            ..snapshot
        });
        let page = page_of(&doc_file, lines);
        testing::tell(this, vec![connected, page], cx);
    });
    let window = testing::draw(cx, &workbench);
    window.update(|window, cx| {
        window.activate_window();
        workbench.update(cx, |this, cx| {
            let focus = this.writing_focus("t", cx).unwrap();
            window.focus(&focus, cx);
        });
    });
    window.run_until_parked();
    (workbench, window)
}

/// A window with the writing pane `t` showing `ab`, its field with the keyboard.
fn writing(cx: &mut TestAppContext) -> (Entity<Workbench>, &mut VisualTestContext) {
    open_writing(cx, "text", &["ab"], 1, false)
}

/// The text of the field, and whether the question of a discard is on screen (`None` when
/// typing is not paused).
fn held(window: &mut VisualTestContext, workbench: &Entity<Workbench>) -> (String, Option<bool>) {
    window.run_until_parked();
    workbench.update(window, |this, cx| {
        let field = this.writing_field(cx, "t");
        let text = field.read(cx).draft().text().to_owned();
        let file = this.state.editors.file_of_pane("t").unwrap();
        (text, file.paused().map(|paused| paused.asks))
    })
}

fn selected(window: &mut VisualTestContext, workbench: &Entity<Workbench>) -> Option<String> {
    window.run_until_parked();
    workbench.update(window, |this, cx| {
        this.writing_field(cx, "t")
            .read(cx)
            .draft()
            .selected_text()
            .map(str::to_owned)
    })
}

fn tell(window: &mut VisualTestContext, workbench: &Entity<Workbench>, events: Vec<Event>) {
    workbench.update(window, |this, cx| testing::tell(this, events, cx));
}

fn land_replay(
    window: &mut VisualTestContext,
    workbench: &Entity<Workbench>,
    revision: u64,
    cursor: (u32, u32),
    lines: &[&str],
) {
    tell(
        window,
        workbench,
        vec![
            replayed(revision, true, Some(cursor)),
            text_page(revision, lines),
        ],
    );
}

fn place_caret(window: &mut VisualTestContext, workbench: &Entity<Workbench>, at: usize) {
    workbench.update(window, |this, cx| {
        let field = this.writing_field(cx, "t");
        field.update(cx, |field, cx| field.place_caret(at, cx));
    });
}

fn assume_kinds(
    window: &mut VisualTestContext,
    workbench: &Entity<Workbench>,
    kinds: impl IntoIterator<Item = (usize, ScreenplayElementKind)>,
) {
    workbench.update(window, |this, _| {
        for (line, kind) in kinds {
            this.state.writings.assume("t", line, kind);
        }
    });
}

fn sent_has(this: &Workbench, check: impl Fn(&Command) -> bool) -> bool {
    this.sent.iter().any(check)
}

#[gpui::test]
fn a_paused_writing_pane_keeps_its_text_through_every_key_that_would_edit(cx: &mut TestAppContext) {
    let (workbench, window) = writing(cx);
    window.simulate_keystrokes("secondary-a");
    window.run_until_parked();
    assert!(window.debug_bounds("writing-toolbar").is_some());
    window.simulate_input("x");
    let typed = held(window, &workbench);
    assert_eq!(typed.1, None);
    assert!(typed.0.contains('x'), "{typed:?}");
    tell(window, &workbench, vec![refused_write()]);
    let paused = (typed.0.clone(), Some(false));
    assert_eq!(held(window, &workbench), paused);
    assert!(window.debug_bounds("paused-line").is_some());
    format_all(window, &workbench, WritingFormatKind::Bold);
    workbench.update(window, |this, cx| {
        let field = this.writing_field(cx, "t");
        assert!(field.read(cx).draft().has_selection());
    });
    window.run_until_parked();
    assert!(window.debug_bounds("writing-toolbar").is_none());
    window.simulate_input("y");
    window.simulate_keystrokes("enter tab shift-tab backspace delete ctrl-z ctrl-x");
    assert_eq!(held(window, &workbench), paused);
    window.simulate_keystrokes("ctrl-shift-backspace");
    assert_eq!(held(window, &workbench), (typed.0.clone(), Some(true)));
    window.simulate_keystrokes("escape");
    assert_eq!(held(window, &workbench), paused);
}

#[gpui::test]
fn screenplay_tab_to_parenthetical_places_caret_inside_parens(cx: &mut TestAppContext) {
    let (workbench, window) = open_writing(cx, "screenplay", &["Hello there."], 1, false);
    assume_kinds(window, &workbench, [(0, ScreenplayElementKind::Dialogue)]);
    place_caret(window, &workbench, "Hello there.".len());
    window.simulate_keystrokes("tab");
    window.simulate_input("whispering");
    assert_eq!(held(window, &workbench).0, "Hello there.\n\n(whispering)");
}

#[gpui::test]
fn screenplay_tab_over_selection_advances_the_line_of_its_start(cx: &mut TestAppContext) {
    let (workbench, window) =
        open_writing(cx, "screenplay", &["INT. ROOM - DAY", "", "@ANA"], 3, false);
    assume_kinds(
        window,
        &workbench,
        [
            (0, ScreenplayElementKind::SceneHeading),
            (2, ScreenplayElementKind::Character),
        ],
    );
    place_caret(window, &workbench, 0);
    window.simulate_keystrokes("shift-down shift-down shift-right shift-right");
    workbench.update(window, |this, cx| {
        let field = this.writing_field(cx, "t");
        let (anchor, caret) = field.read(cx).selection_ends();
        assert_eq!(anchor, 0);
        assert!(caret > "INT. ROOM - DAY\n\n".len());
    });
    window.simulate_keystrokes("tab");
    assert_eq!(held(window, &workbench).0, "INT. ROOM - DAY\n\n\n\n@ANA");
}

#[gpui::test]
fn screenplay_enter_splits_a_line_and_replaces_a_selection(cx: &mut TestAppContext) {
    let (workbench, window) = open_writing(cx, "screenplay", &["first", "second"], 2, false);
    place_caret(window, &workbench, "fir".len());
    window.simulate_keystrokes("enter");
    assert_eq!(held(window, &workbench).0, "fir\nst\nsecond");
    window.simulate_keystrokes("secondary-a enter");
    assert_eq!(held(window, &workbench).0, "\n");
}

#[gpui::test]
fn screenplay_refused_advance_keeps_original_element_kind(cx: &mut TestAppContext) {
    let (workbench, window) = open_writing(cx, "screenplay", &["INT. ROOM"], 5000, false);
    assume_kinds(
        window,
        &workbench,
        [(0, ScreenplayElementKind::SceneHeading)],
    );
    workbench.update(window, |this, cx| {
        let field = this.writing_field(cx, "t");
        field.update(cx, |field, cx| {
            field.load("INT. ROOM", Some("INT. ROOM".len()), cx);
        });
        this.screenplay_advance("t", false, cx);
        assert_eq!(
            this.state.writings.kind_at("t", 0),
            Some(ScreenplayElementKind::SceneHeading)
        );
    });
}

#[gpui::test]
fn slide_show_leaves_command_shortcuts_unhandled_and_keeps_show_when_presenting_unfocused_pane(
    cx: &mut TestAppContext,
) {
    let (workbench, window) = open_writing(cx, "presentation", &["# One", "---", "# Two"], 3, true);
    workbench.update(window, |this, cx| {
        let doc_file = file_json("presentations/deck.md", 3);
        let structure = Event::Writing(WritingEvent::Structure(Box::new(testing::typed(
            json!({
                "document": {
                    "file": doc_file, "kind": "presentation", "section": "presentations",
                    "sidecarRevision": "1", "font": "reading_serif",
                    "focusMode": false, "fullWidth": false
                },
                "slides": [
                    {"index": 0, "startLine": 0, "endLine": 1, "heading": "One", "notes": "", "imagePaths": []},
                    {"index": 1, "startLine": 2, "endLine": 3, "heading": "Two", "notes": "", "imagePaths": []}
                ],
                "scenes": [], "elements": [], "variants": [], "beats": [],
                "wordCount": 2, "truncated": false
            }),
        ))));
        testing::tell(this, vec![structure], cx);
        // Focus another pane, then click Present on the presentation pane.
        this.state.focus_pane("other");
        this.present("t", cx);
    });
    window.run_until_parked();
    workbench.update(window, |this, cx| {
        assert_eq!(
            this.state.focused_pane().map(|pane| pane.pane_id.as_str()),
            Some("t")
        );
        assert!(this.panes.of("t").writing.show.is_some());
        assert!(!this.show_input("t", (ShowInput::Other, true), cx));
        assert!(this.show_input("t", (ShowInput::RightArrow, false), cx));
        assert!(this.show_input("t", (ShowInput::Escape, false), cx));
        assert!(this.panes.of("t").writing.show.is_none());
    });
}

#[gpui::test]
fn switching_workspace_on_a_section_place_loads_the_new_workspaces_list(cx: &mut TestAppContext) {
    let (workbench, window) = writing(cx);
    workbench.update(window, |this, cx| {
        this.place_stage(&WritingSection::Texts, "w1", cx);
        this.place_search(&WritingSection::Texts, cx);
        this.place_new(&WritingSection::Texts, cx);
        this.sent.clear();
        this.place_stage(&WritingSection::Texts, "w2", cx);
        assert!(this.places.of(&WritingSection::Texts).search.is_none());
        assert!(this.places.of(&WritingSection::Texts).form.is_none());
        assert!(sent_has(this, |command| matches!(
            command,
            Command::Writing(WritingCommand::List {
                workspace_id,
                section: WritingSection::Texts,
                cursor: None,
            }) if workspace_id == "w2"
        )));
    });
}

#[gpui::test]
fn writing_undo_holds_input_in_field_and_plays_it_on_land_and_disconnect(cx: &mut TestAppContext) {
    let (workbench, window) = open_writing(cx, "text", &["one two three"], 1, false);
    let undo_key = if shortcuts::ON_MAC { "cmd-z" } else { "ctrl-z" };
    let word_back = if shortcuts::ON_MAC {
        "alt-backspace"
    } else {
        "ctrl-backspace"
    };
    window.simulate_keystrokes(undo_key);
    window.simulate_keystrokes(word_back);
    window.simulate_input("new");
    window.simulate_keystrokes(undo_key);
    window.simulate_input("!");
    // Nothing changed on screen while the first undo is on its way.
    assert_eq!(held(window, &workbench).0, "one two three");
    workbench.update(window, |this, _| this.sent.clear());
    land_replay(window, &workbench, 2, (0, 7), &["one two"]);
    // Word deletion and "new" played onto "one two", stopping at the queued second undo.
    assert_eq!(held(window, &workbench).0, "one new");
    workbench.update(window, |this, _| {
        assert!(sent_has(this, |command| matches!(
            command,
            Command::Editor(EditorCommand::Write { base, .. }) if base == "2"
        )));
    });
    // Connection drops before the second undo answers: remaining held input plays offline.
    tell(window, &workbench, vec![Event::Disconnected("gone".into())]);
    assert_eq!(held(window, &workbench).0, "one new!");
}

fn ack_write(this: &mut Workbench, revision: u64, lines: u32, cx: &mut gpui::Context<Workbench>) {
    let key = this
        .sent
        .iter()
        .rev()
        .find_map(|command| match command {
            Command::Editor(EditorCommand::Write { key, .. }) => Some(key.clone()),
            _ => None,
        })
        .unwrap();
    let written = Event::Editor(EditorEvent::Written {
        file_id: "f".into(),
        key,
        result: Box::new(testing::typed(json!({
            "file": file_at("texts/essay.md", revision, lines), "changedLines": [0]
        }))),
    });
    testing::tell(this, vec![written], cx);
}

#[gpui::test]
fn an_external_page_keeps_the_writing_selection_instead_of_collapsing_it(cx: &mut TestAppContext) {
    let (workbench, window) = open_writing(cx, "text", &["hello worl"], 1, false);
    place_caret(window, &workbench, "hello worl".len());
    window.simulate_input("d");
    workbench.update(window, |this, cx| ack_write(this, 2, 1, cx));
    place_caret(window, &workbench, 0);
    window.simulate_keystrokes("shift-right shift-right shift-right shift-right shift-right");
    assert_eq!(selected(window, &workbench).as_deref(), Some("hello"));
    tell(window, &workbench, vec![text_page(3, &["hello world!"])]);
    assert_eq!(held(window, &workbench).0, "hello world!");
    assert_eq!(selected(window, &workbench).as_deref(), Some("hello"));
}

#[gpui::test]
fn writing_held_input_drops_on_failure_waits_past_refused_edit_and_clears_layout(
    cx: &mut TestAppContext,
) {
    let (workbench, window) = open_writing(cx, "text", &["0123456789abcdef", "z"], 2, false);
    let undo_key = if shortcuts::ON_MAC { "cmd-z" } else { "ctrl-z" };
    let paste_key = if shortcuts::ON_MAC { "cmd-v" } else { "ctrl-v" };

    // 1. Failed replay and failed read drop held input instead of playing it on stale text.
    window.simulate_keystrokes(undo_key);
    window.simulate_input("!");
    tell(
        window,
        &workbench,
        vec![Event::Editor(EditorEvent::Failed(Failure::Replay(
            "f".into(),
        )))],
    );
    assert_eq!(held(window, &workbench).0, "0123456789abcdef\nz");
    window.simulate_input("?");
    tell(
        window,
        &workbench,
        vec![Event::Editor(EditorEvent::Failed(Failure::Read {
            file_id: "f".into(),
            from_line: 0,
            attempt: 0,
            reason: "gone".into(),
        }))],
    );
    assert_eq!(held(window, &workbench).0, "0123456789abcdef\nz");

    // 2. Loading clears the painted layout, so a held Up uses the new text's lines.
    window.simulate_keystrokes(undo_key);
    window.simulate_keystrokes("up");
    window.simulate_input("X");
    land_replay(window, &workbench, 2, (1, 2), &["ab", "cd"]);
    assert_eq!(held(window, &workbench).0, "abX\ncd");
    workbench.update(window, |this, cx| ack_write(this, 3, 2, cx));

    // 3. A refused edit before a held Undo reverts without playing input queued after the Undo.
    let too_big = "x".repeat(soyeht_protocol::limits::EDITOR_EDIT_BYTES + 1);
    window.update(|_, cx| cx.write_to_clipboard(gpui::ClipboardItem::new_string(too_big)));
    window.simulate_keystrokes(undo_key);
    window.simulate_keystrokes(paste_key);
    window.simulate_keystrokes(undo_key);
    window.simulate_input("Z");
    land_replay(window, &workbench, 4, (0, 2), &["ab"]);
    assert_eq!(held(window, &workbench).0, "ab");
    land_replay(window, &workbench, 5, (0, 1), &["a"]);
    assert_eq!(held(window, &workbench).0, "aZ");
}

fn writes_on(this: &Workbench, on: &str) -> bool {
    sent_has(
        this,
        |command| matches!(command, Command::Editor(EditorCommand::Write { base, .. }) if base == on),
    )
}

/// Selects the whole text of the page and formats it.
fn format_all(
    window: &mut VisualTestContext,
    workbench: &Entity<Workbench>,
    kind: WritingFormatKind,
) {
    window.simulate_keystrokes("secondary-a");
    workbench.update(window, |this, cx| this.format_selection("t", kind, cx));
}

#[gpui::test]
fn writing_format_holds_input_until_formatted_page_lands(cx: &mut TestAppContext) {
    let (workbench, window) = open_writing(cx, "text", &["hello world"], 1, false);
    format_all(window, &workbench, WritingFormatKind::Bold);
    window.simulate_input("!");
    // Held while writing.format is in flight: text stays unformatted and no write is sent.
    assert_eq!(held(window, &workbench).0, "hello world");
    workbench.update(window, |this, _| assert!(!writes_on(this, "1")));
    // Still held while the follow-up Read is in flight.
    tell(
        window,
        &workbench,
        vec![Event::Writing(WritingEvent::Formatted(testing::typed(
            file_at("texts/essay.md", 2, 1),
        )))],
    );
    assert_eq!(held(window, &workbench).0, "hello world");
    // Released onto the formatted page once it lands.
    tell(window, &workbench, vec![text_page(2, &["**hello world**"])]);
    assert_eq!(held(window, &workbench).0, "**hello world**!");
    workbench.update(window, |this, cx| {
        assert!(writes_on(this, "2"));
        ack_write(this, 3, 1, cx);
    });
    // A format that fails releases held keys too.
    format_all(window, &workbench, WritingFormatKind::Italic);
    window.simulate_input("?");
    assert!(!held(window, &workbench).0.contains('?'));
    tell(
        window,
        &workbench,
        vec![Event::Writing(WritingEvent::Failed(
            WritingFailure::Format {
                file_id: "f".into(),
            },
        ))],
    );
    assert!(held(window, &workbench).0.contains('?'));
}

#[gpui::test]
fn writing_toolbar_hides_and_format_ignores_clicks_while_landing(cx: &mut TestAppContext) {
    let (workbench, window) = open_writing(cx, "text", &["hello world"], 1, false);
    let undo_key = if shortcuts::ON_MAC { "cmd-z" } else { "ctrl-z" };
    for (keys, shown) in [("secondary-a", true), (undo_key, false)] {
        window.simulate_keystrokes(keys);
        window.run_until_parked();
        assert_eq!(window.debug_bounds("writing-toolbar").is_some(), shown);
    }
    workbench.update(window, |this, cx| {
        this.sent.clear();
        this.format_selection("t", WritingFormatKind::Bold, cx);
        assert!(!sent_has(this, |command| {
            matches!(command, Command::Writing(WritingCommand::Format { .. }))
        }));
        assert!(this.writing_field(cx, "t").read(cx).draft().has_selection());
    });
}
