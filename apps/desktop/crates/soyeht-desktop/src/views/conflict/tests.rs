//! The banner of a conflict in the editor pane and the writing pane, drawn in GPUI's test
//! window: the same banner, its keyboard path, and what neither Enter nor a double click does.

use crate::{
    shortcuts::ON_MAC,
    workbench::{
        Workbench,
        machines::testing::{self, typed},
    },
};
use gpui::{
    Entity, Focusable, KeyUpEvent, Keystroke, Modifiers, MouseButton, MouseDownEvent, MouseUpEvent,
    TestAppContext, VisualTestContext,
};
use serde_json::{Value, json};
use soyeht_client::{
    Event,
    editor::{ConflictView, EditorEvent, Failure},
};
use soyeht_protocol::{EngineCapability, EventName, FileConflictChoice, WritingKind};

pub(super) const PANES: [&str; 2] = ["editor", "writing"];

/// The file of the pane `t`, at `revision`: in conflict with version 2 of the disk, or not.
fn doc(revision: u64, conflicted: bool) -> Value {
    json!({
        "fileId": "f", "paneId": "t", "workspaceId": "w", "path": "notes.md",
        "language": "markdown", "revision": revision.to_string(), "diskRevision": "2",
        "lineCount": 1, "byteCount": "4", "dirty": conflicted, "conflicted": conflicted,
        "watching": true
    })
}

fn page(file: Value, text: &str) -> Event {
    Event::Editor(EditorEvent::Page(Box::new(typed(json!({
        "file": file, "source": "buffer", "fromLine": 0, "toLine": 1,
        "lines": [{"line": 0, "text": text, "highlights": []}]
    })))))
}

/// The answer to a write in a conflict (contract 09 item 15): the draft, two lines now, is at
/// `revision`, the disk keeps its version and the conflict stands.
fn written_in_conflict(window: &Workbench, revision: u64) -> Event {
    let mut file = doc(revision, true);
    file["lineCount"] = json!(2);
    file["byteCount"] = json!("5");
    testing::write_taken(window, json!({"file": file, "changedLines": [0, 1]}))
}

/// The engine says the disk text is the file's now, as after a choice made on another client.
pub(super) fn taken_elsewhere() -> Event {
    Event::Notification {
        name: EventName::FileChangedOnDisk,
        params: json!({
            "eventId": "1", "at": "now", "fileId": "f", "diskRevision": "2",
            "changedLines": [0]
        }),
    }
}

pub(super) fn tell(workbench: &Entity<Workbench>, cx: &mut VisualTestContext, events: Vec<Event>) {
    cx.update(|_, cx| workbench.update(cx, |this, cx| testing::tell(this, events, cx)));
    redraw(cx);
}

fn redraw(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear();
    });
    cx.run_until_parked();
}

/// A window whose one pane, of `mode`, shows the draft `mine` in conflict, with the keyboard.
pub(super) fn in_conflict<'a>(
    cx: &'a mut TestAppContext,
    mode: &str,
) -> (Entity<Workbench>, &'a mut VisualTestContext) {
    let takes_choices = serde_json::to_value(EngineCapability::ConflictChoice).unwrap();
    in_conflict_with(cx, mode, vec![takes_choices])
}

/// As [`in_conflict`], with an engine that lists `capabilities`.
pub(super) fn in_conflict_with<'a>(
    cx: &'a mut TestAppContext,
    mode: &str,
    capabilities: Vec<Value>,
) -> (Entity<Workbench>, &'a mut VisualTestContext) {
    let workbench = testing::window(cx, false);
    let mut snapshot = testing::snapshot(mode);
    if mode == "writing" {
        snapshot.panes[0].writing_kind = Some(WritingKind::Text);
    }
    snapshot.files = vec![typed(doc(1, true))];
    snapshot.capabilities = capabilities;
    let events = vec![Event::Connected(snapshot), page(doc(1, true), "mine")];
    workbench.update(cx, |this, cx| testing::tell(this, events, cx));
    let window = testing::draw(cx, &workbench);
    window.update(|window, cx| {
        workbench.update(cx, |this, cx| this.focus_pane("t", window, cx));
    });
    redraw(window);
    (workbench, window)
}

/// Runs `check` on a conflict in the editor pane, and again in the writing pane.
pub(super) fn in_both_panes(
    cx: &mut TestAppContext,
    check: impl Fn(&str, &Entity<Workbench>, &mut VisualTestContext),
) {
    for mode in PANES {
        let (workbench, window) = in_conflict(cx, mode);
        check(mode, &workbench, window);
    }
}

pub(super) fn view(
    workbench: &Entity<Workbench>,
    cx: &mut VisualTestContext,
) -> Option<ConflictView> {
    cx.update(|_, cx| {
        let file = workbench.read(cx).state.editors.file_of_pane("t");
        file.unwrap().conflict()
    })
}

/// The lines of the page, joined.
pub(super) fn text(workbench: &Entity<Workbench>, cx: &mut VisualTestContext) -> String {
    cx.update(|_, cx| {
        let file = workbench.read(cx).state.editors.file_of_pane("t").unwrap();
        let lines = &file.page.as_ref().unwrap().lines;
        lines
            .iter()
            .map(|line| line.text.as_str())
            .collect::<Vec<_>>()
            .join("\n")
    })
}

/// Whether the keyboard is with the pane's text: the window for an editor, the field for a
/// document.
pub(super) fn text_has_keyboard(workbench: &Entity<Workbench>, cx: &mut VisualTestContext) -> bool {
    cx.update(|window, cx| {
        let this = workbench.read(cx);
        let field = this.panes.get("t").and_then(|ui| ui.writing.field.as_ref());
        match field {
            Some(field) => field.focus_handle(cx).is_focused(window),
            None => this.focus.is_focused(window),
        }
    })
}

pub(super) fn press(cx: &mut VisualTestContext, keys: &str) {
    cx.simulate_keystrokes(keys);
    redraw(cx);
}

/// Enter pressed and released, which is what presses the button that has the keyboard.
pub(super) fn enter(cx: &mut VisualTestContext) {
    cx.simulate_keystrokes("enter");
    cx.simulate_event(KeyUpEvent {
        keystroke: Keystroke::parse("enter").unwrap(),
    });
    redraw(cx);
}

/// The press number `count` of a run of clicks on what carries `selector`.
pub(super) fn click(cx: &mut VisualTestContext, selector: &'static str, count: usize) {
    let position = cx.debug_bounds(selector).expect(selector).center();
    cx.simulate_event(MouseDownEvent {
        button: MouseButton::Left,
        position,
        modifiers: Modifiers::default(),
        click_count: count,
        first_mouse: false,
    });
    cx.simulate_event(MouseUpEvent {
        button: MouseButton::Left,
        position,
        modifiers: Modifiers::default(),
        click_count: count,
    });
    redraw(cx);
}

/// Takes the keyboard to "Use the disk version" and presses it.
fn ask_from_the_keyboard(cx: &mut VisualTestContext) {
    press(cx, "f6");
    press(cx, "tab");
    enter(cx);
}

#[gpui::test]
fn both_panes_draw_the_same_banner_and_enter_in_the_text_chooses_nothing(cx: &mut TestAppContext) {
    in_both_panes(cx, |mode, workbench, cx| {
        for part in [
            "conflict-banner",
            "conflict-keep-draft",
            "conflict-use-disk",
        ] {
            assert!(cx.debug_bounds(part).is_some(), "{mode}: {part}");
        }
        let before = text(workbench, cx);
        enter(cx);
        assert_ne!(text(workbench, cx), before, "{mode}: Enter is the text's");
        let answer = workbench.read_with(cx, |this, _| written_in_conflict(this, 2));
        tell(workbench, cx, vec![answer]);
        let shown = view(workbench, cx).unwrap();
        assert!(!shown.sending && shown.asked.is_none(), "{mode}");
        assert!(cx.debug_bounds("conflict-banner").is_some(), "{mode}");
    });
}

#[gpui::test]
fn the_keyboard_keeps_the_draft_and_a_choice_in_flight_cannot_be_pressed_again(
    cx: &mut TestAppContext,
) {
    in_both_panes(cx, |mode, workbench, cx| {
        press(cx, "f6");
        assert!(!text_has_keyboard(workbench, cx), "{mode}");
        assert!(!view(workbench, cx).unwrap().sending, "F6 chooses nothing");
        let before = text(workbench, cx);
        enter(cx);
        assert!(view(workbench, cx).unwrap().sending, "{mode}");
        assert_eq!(text(workbench, cx), before, "{mode}: Enter is the button's");
        assert!(text_has_keyboard(workbench, cx), "{mode}");
        click(cx, "conflict-use-disk", 1);
        assert_eq!(view(workbench, cx).unwrap().asked, None, "disabled");
    });
}

#[gpui::test]
fn escape_and_f6_give_the_keyboard_back_to_the_text_and_choose_nothing(cx: &mut TestAppContext) {
    in_both_panes(cx, |mode, workbench, cx| {
        for (ask, back) in [
            (false, "escape"),
            (false, "f6"),
            (true, "escape"),
            (true, "f6"),
        ] {
            press(cx, "f6");
            if ask {
                press(cx, "tab");
                enter(cx);
            }
            assert!(!text_has_keyboard(workbench, cx), "{mode}: {back}");
            press(cx, back);
            assert!(text_has_keyboard(workbench, cx), "{mode}: {back}");
            let shown = view(workbench, cx).unwrap();
            assert!(shown.asked.is_none() && !shown.sending, "{mode}: {back}");
        }
    });
}

#[gpui::test]
fn the_question_starts_on_cancel_and_enter_there_keeps_the_draft(cx: &mut TestAppContext) {
    in_both_panes(cx, |mode, workbench, cx| {
        ask_from_the_keyboard(cx);
        assert_eq!(view(workbench, cx).unwrap().asked.as_deref(), Some("2"));
        assert!(cx.debug_bounds("conflict-confirm").is_some(), "{mode}");
        enter(cx);
        let shown = view(workbench, cx).unwrap();
        assert!(shown.asked.is_none() && !shown.sending, "{mode}");
        assert!(text_has_keyboard(workbench, cx), "{mode}");
        // A second Enter is the text's, not a button's.
        enter(cx);
        assert!(!view(workbench, cx).unwrap().sending, "{mode}");
    });
}

#[gpui::test]
fn the_disk_version_is_confirmed_from_the_keyboard_but_not_by_a_double_click(
    cx: &mut TestAppContext,
) {
    in_both_panes(cx, |mode, workbench, cx| {
        click(cx, "conflict-use-disk", 1);
        click(cx, "conflict-confirm", 2);
        assert!(!view(workbench, cx).unwrap().sending, "{mode}");
        press(cx, "tab");
        enter(cx);
        assert!(view(workbench, cx).unwrap().sending, "{mode}");
    });
}

#[gpui::test]
fn a_choice_made_elsewhere_gives_the_keyboard_back_to_the_text(cx: &mut TestAppContext) {
    in_both_panes(cx, |mode, workbench, cx| {
        press(cx, "f6");
        tell(workbench, cx, vec![taken_elsewhere()]);
        assert_eq!(view(workbench, cx), None, "{mode}");
        assert!(cx.debug_bounds("conflict-banner").is_none(), "{mode}");
        assert!(text_has_keyboard(workbench, cx), "{mode}");
    });
}

#[gpui::test]
fn undo_after_the_disk_version_brings_no_draft_back_into_a_document(cx: &mut TestAppContext) {
    let (workbench, cx) = in_conflict(cx, "writing");
    ask_from_the_keyboard(cx);
    press(cx, "tab");
    enter(cx);
    let kept = Event::Editor(EditorEvent::Kept {
        file_id: "f".into(),
        keep: FileConflictChoice::Disk,
        file: Box::new(typed(doc(2, false))),
    });
    tell(&workbench, cx, vec![kept, page(doc(2, false), "theirs")]);
    press(cx, if ON_MAC { "cmd-z" } else { "ctrl-z" });
    assert_eq!(text(&workbench, cx), "theirs");
}

#[gpui::test]
fn a_choice_that_got_no_answer_leaves_the_banner_to_be_pressed_again(cx: &mut TestAppContext) {
    in_both_panes(cx, |_, workbench, cx| {
        click(cx, "conflict-keep-draft", 1);
        let failed = Event::Editor(EditorEvent::Failed(Failure::Choice {
            file_id: "f".into(),
            stale: false,
        }));
        tell(workbench, cx, vec![failed]);
        click(cx, "conflict-use-disk", 1);
        assert_eq!(view(workbench, cx).unwrap().asked.as_deref(), Some("2"));
    });
}

#[gpui::test]
fn an_engine_that_takes_no_choice_gets_a_banner_with_no_buttons(cx: &mut TestAppContext) {
    for mode in PANES {
        let (workbench, cx) = in_conflict_with(cx, mode, Vec::new());
        assert!(cx.debug_bounds("conflict-banner").is_some(), "{mode}");
        for part in ["conflict-keep-draft", "conflict-use-disk"] {
            assert!(cx.debug_bounds(part).is_none(), "{mode}: {part}");
        }
        // F6 goes to the one button there is, which loses nothing.
        press(cx, "f6");
        assert!(!text_has_keyboard(&workbench, cx), "{mode}");
        enter(cx);
        assert!(!view(&workbench, cx).unwrap().sending, "{mode}");
    }
}
