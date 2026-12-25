//! When a window asks for the count of a document that is written. The rule is
//! `soyeht_client::writing`'s; here is that the window looks when it is due, with no key and no
//! paint to make it look.

use crate::workbench::{
    Workbench,
    machines::testing::{self, pass, typed},
};
use gpui::{Entity, TestAppContext, VisualTestContext};
use serde_json::{Value, json};
use soyeht_client::{
    Command, Event, Snapshot,
    editor::{EditorCommand, EditorEvent},
    writing::{Command as WritingCommand, WritingEvent},
};
use soyeht_protocol::{
    WritingKind,
    client_policy::{WRITING_COUNT_EVERY_MS, WRITING_COUNT_STILL_MS},
};
use std::time::Duration;

const EVERY: Duration = Duration::from_millis(WRITING_COUNT_EVERY_MS);
const STILL: Duration = Duration::from_millis(WRITING_COUNT_STILL_MS);
const MOMENT: Duration = Duration::from_millis(1);

fn file(revision: usize) -> Value {
    json!({
        "fileId": "f", "paneId": "t", "workspaceId": "w", "path": "texts/essay.md",
        "language": "markdown", "revision": revision.to_string(), "diskRevision": "1",
        "lineCount": 1, "byteCount": "3", "dirty": false, "conflicted": false, "watching": true
    })
}

fn document(revision: usize) -> Value {
    json!({
        "file": file(revision), "kind": "text", "section": "texts", "sidecarRevision": "1",
        "font": "reading_serif", "focusMode": false, "fullWidth": false
    })
}

/// A window with the text "one" in its pane `t`, counted when it opened.
fn open(cx: &mut TestAppContext) -> Entity<Workbench> {
    let window = testing::window(cx, false);
    let mut opened = Snapshot {
        files: vec![typed(file(1))],
        writing: vec![typed(document(1))],
        ..testing::snapshot("writing")
    };
    opened.panes[0].writing_kind = Some(WritingKind::Text);
    let page = json!({
        "file": file(1), "source": "buffer", "fromLine": 0, "toLine": 1,
        "lines": [{ "line": 0, "text": "one", "highlights": [] }]
    });
    let events = vec![
        Event::Connected(opened),
        Event::Editor(EditorEvent::Page(Box::new(typed(page)))),
    ];
    window.update(cx, |this, cx| testing::tell(this, events, cx));
    assert_eq!(counts(&window, cx), ["1"]);
    counted(&window, cx, 1);
    window
}

/// The person types a letter; the text then has `letters` of them after "one".
fn types(window: &Entity<Workbench>, cx: &mut TestAppContext, letters: usize) {
    let text = format!("one{}", "a".repeat(letters));
    window.update(cx, |this, cx| {
        let caret = (text.len(), text.len());
        let effects = this.state.writing_retype("t", &text, caret).unwrap();
        this.run_effects(effects);
        cx.notify();
    });
}

/// The engine took the write that was sent last, which made `revision`.
fn taken(window: &Workbench, revision: usize) -> Event {
    let result = json!({ "file": file(revision), "changedLines": [0] });
    let key = window.sent.iter().rev().find_map(|command| match command {
        Command::Editor(EditorCommand::Write { key, .. }) => Some(key.clone()),
        _ => None,
    });
    Event::Editor(EditorEvent::Written {
        file_id: "f".into(),
        key: key.expect("a write was sent"),
        result: Box::new(typed(result)),
    })
}

fn told(window: &Entity<Workbench>, cx: &mut TestAppContext, event: Event) {
    window.update(cx, |this, cx| testing::tell(this, vec![event], cx));
}

fn written(window: &Entity<Workbench>, cx: &mut TestAppContext, revision: usize) {
    let event = window.read_with(cx, |this, _| taken(this, revision));
    told(window, cx, event);
}

/// The engine answers with the count of `revision`.
fn counted(window: &Entity<Workbench>, cx: &mut TestAppContext, revision: usize) {
    let event = Event::Writing(WritingEvent::Structure(Box::new(typed(json!({
        "document": document(revision), "slides": [], "scenes": [], "elements": [],
        "variants": [], "beats": [], "wordCount": revision, "truncated": false
    })))));
    told(window, cx, event);
}

/// The revisions the window asked the count of.
fn counts(window: &Entity<Workbench>, cx: &TestAppContext) -> Vec<String> {
    window.read_with(cx, |this, _| {
        let asked = this.sent.iter().filter_map(|command| match command {
            Command::Writing(WritingCommand::Structure { revision, .. }) => Some(revision.clone()),
            _ => None,
        });
        asked.collect()
    })
}

#[gpui::test]
fn a_text_that_is_still_is_counted_with_no_further_input(cx: &mut TestAppContext) {
    let window = open(cx);
    let drawn: &mut VisualTestContext = testing::draw(cx, &window);
    pass(drawn, EVERY);
    types(&window, drawn, 1);
    written(&window, drawn, 2);
    drawn.run_until_parked();

    pass(drawn, STILL - MOMENT);
    assert_eq!(counts(&window, drawn), ["1"]);
    pass(drawn, MOMENT);
    assert_eq!(counts(&window, drawn), ["1", "2"]);
}

#[gpui::test]
fn a_timer_that_wakes_early_waits_for_what_is_left(cx: &mut TestAppContext) {
    // It is not drawn, so no paint looks in place of the timer.
    let window = open(cx);
    pass(cx, EVERY);
    types(&window, cx, 1);
    window.update(cx, |this, cx| {
        // As `count_writings` does when the answer comes, but for the time.
        let event = taken(this, 2);
        this.state.apply(event);
        let now = cx.background_executor().now();
        assert!(this.state.writing_tick(now).is_empty());
        let wait = this.state.writings.until_next_count(now).unwrap();
        Workbench::count_writings_in(wait - MOMENT, cx);
    });

    pass(cx, STILL - MOMENT);
    assert_eq!(counts(&window, cx), ["1"]);
    pass(cx, MOMENT);
    assert_eq!(counts(&window, cx), ["1", "2"]);
}

#[gpui::test]
fn steady_typing_is_counted_about_once_a_second(cx: &mut TestAppContext) {
    let key = Duration::from_millis(150);
    let window = open(cx);
    let drawn: &mut VisualTestContext = testing::draw(cx, &window);
    let (mut asked, mut since) = (1, Duration::ZERO);
    for letters in 1..=20 {
        types(&window, drawn, letters);
        written(&window, drawn, letters + 1);
        drawn.run_until_parked();
        pass(drawn, key);
        since += key;
        if counts(&window, drawn).len() > asked {
            asked += 1;
            assert!(since >= EVERY && since <= EVERY + key * 2, "{since:?}");
            since = Duration::ZERO;
            counted(&window, drawn, letters + 1);
        }
    }
    assert!(asked >= 3, "{asked}");
}

#[gpui::test]
fn a_count_that_is_late_goes_before_the_next_write(cx: &mut TestAppContext) {
    let window = open(cx);
    for letters in 1..=3 {
        types(&window, cx, letters);
    }
    pass(cx, EVERY);
    written(&window, cx, 2);
    pass(cx, EVERY);
    written(&window, cx, 3);
    window.read_with(cx, |this, _| {
        let last = this.sent.last_chunk::<2>().unwrap();
        assert!(
            matches!(
                last,
                [
                    Command::Writing(WritingCommand::Structure { revision, .. }),
                    Command::Editor(EditorCommand::Write { .. })
                ] if revision == "3"
            ),
            "{last:?}"
        );
    });
}
