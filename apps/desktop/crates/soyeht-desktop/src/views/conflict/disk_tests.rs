//! The view of the disk text of a conflict in GPUI's test window, in both panes: what it shows,
//! its keyboard, and that nothing done there changes a text.

use super::tests::{
    click, enter, in_both_panes, in_conflict, press, taken_elsewhere, tell, text,
    text_has_keyboard, view,
};
use crate::shortcuts::ON_MAC;
use crate::workbench::{Workbench, machines::testing::typed};
use gpui::{ClipboardItem, Entity, TestAppContext, VisualTestContext};
use serde_json::json;
use soyeht_client::{
    Event,
    editor::{DiskView, EditorEvent, Failure, PageRequest},
};
use soyeht_protocol::limits::EDITOR_VIEWPORT_LINES;

fn request(from_line: u32, lines: usize) -> PageRequest {
    PageRequest {
        file_id: "f".into(),
        from_line,
        lines: u32::try_from(lines).unwrap(),
        attempt: 0,
    }
}

/// The engine's answer to the read of the first page: `count` lines of the disk text.
fn disk_page(count: u32) -> Event {
    let lines: Vec<_> = (0..count)
        .map(|line| json!({"line": line, "text": format!("theirs {line}"), "highlights": []}))
        .collect();
    let file = json!({
        "fileId": "f", "paneId": "t", "workspaceId": "w", "path": "notes.md",
        "language": "markdown", "revision": "1", "diskRevision": "2", "lineCount": 1,
        "byteCount": "4", "dirty": true, "conflicted": true, "watching": true
    });
    Event::Editor(EditorEvent::Disk {
        request: request(0, EDITOR_VIEWPORT_LINES),
        result: Box::new(typed(json!({
            "file": file, "source": "disk", "fromLine": 0, "toLine": count, "lines": lines
        }))),
    })
}

/// The engine's refusal of the read past a page of `count` lines: the text ends there.
fn ends_at(count: u32) -> Event {
    Event::Editor(EditorEvent::Failed(Failure::Disk {
        request: request(count, 1),
        reason: None,
    }))
}

fn disk(workbench: &Entity<Workbench>, cx: &mut VisualTestContext) -> Option<DiskView> {
    cx.update(|_, cx| {
        let file = workbench.read(cx).state.editors.file_of_pane("t");
        file.unwrap().disk_view()
    })
}

/// Opens the view and gives it the disk text of `count` lines, which is all of it.
fn open(workbench: &Entity<Workbench>, cx: &mut VisualTestContext, count: u32) {
    click(cx, "conflict-compare", 1);
    tell(workbench, cx, vec![disk_page(count)]);
    tell(workbench, cx, vec![ends_at(count)]);
}

/// Runs `check` on the disk text of two lines, in the editor pane and again in the writing pane.
fn in_both_views(
    cx: &mut TestAppContext,
    check: fn(&str, &Entity<Workbench>, &mut VisualTestContext),
) {
    in_both_panes(cx, |mode, workbench, cx| {
        open(workbench, cx, 2);
        check(mode, workbench, cx);
    });
}

/// The view is gone and the keyboard is the text's.
fn assert_back_on_the_draft(mode: &str, workbench: &Entity<Workbench>, cx: &mut VisualTestContext) {
    assert!(disk(workbench, cx).is_none(), "{mode}");
    assert!(text_has_keyboard(workbench, cx), "{mode}");
}

/// Whether nothing of the draft changed and nothing of it is on its way to the engine.
fn draft_untouched(workbench: &Entity<Workbench>, cx: &mut VisualTestContext) -> bool {
    let unsent = cx.update(|_, cx| {
        let file = workbench.read(cx).state.editors.file_of_pane("t");
        file.unwrap().has_unsent()
    });
    !unsent && text(workbench, cx) == "mine"
}

#[gpui::test]
fn the_disk_text_takes_the_place_of_the_draft_and_no_key_changes_either(cx: &mut TestAppContext) {
    in_both_views(cx, |mode, workbench, cx| {
        for part in [
            "conflict-disk-line-2",
            "conflict-keep-draft",
            "conflict-back",
        ] {
            assert!(cx.debug_bounds(part).is_some(), "{mode}: {part}");
        }
        assert!(cx.debug_bounds("conflict-compare").is_none(), "{mode}");
        assert!(!text_has_keyboard(workbench, cx), "{mode}");
        cx.update(|_, cx| cx.write_to_clipboard(ClipboardItem::new_string("pasted".into())));
        let (paste, undo, cut) = if ON_MAC {
            ("cmd-v", "cmd-z", "cmd-x")
        } else {
            ("ctrl-v", "ctrl-z", "ctrl-x")
        };
        for keys in [
            "a",
            "enter",
            "space",
            "backspace",
            "delete",
            paste,
            undo,
            cut,
        ] {
            press(cx, keys);
        }
        assert!(draft_untouched(workbench, cx), "{mode}");
        assert!(
            !view(workbench, cx).unwrap().sending,
            "{mode}: nothing is chosen"
        );
        assert!(disk(workbench, cx).is_some(), "{mode}");
    });
}

#[gpui::test]
fn a_click_on_the_lines_leaves_the_keyboard_on_them(cx: &mut TestAppContext) {
    in_both_views(cx, |mode, workbench, cx| {
        click(cx, "conflict-disk-text", 1);
        press(cx, "a");
        assert!(draft_untouched(workbench, cx), "{mode}");
        press(cx, "escape");
        assert_back_on_the_draft(mode, workbench, cx);
    });
}

#[gpui::test]
fn f6_goes_from_the_disk_text_to_the_choice_and_escape_comes_back_to_it(cx: &mut TestAppContext) {
    in_both_views(cx, |mode, workbench, cx| {
        press(cx, "f6");
        press(cx, "escape");
        assert!(
            disk(workbench, cx).is_some(),
            "{mode}: back to the disk text"
        );
        assert!(!text_has_keyboard(workbench, cx), "{mode}");
        press(cx, "escape");
        assert_back_on_the_draft(mode, workbench, cx);
        assert!(cx.debug_bounds("conflict-compare").is_some(), "{mode}");
        assert!(draft_untouched(workbench, cx), "{mode}");
    });
}

#[gpui::test]
fn return_to_editing_is_reached_with_tab_and_chooses_nothing(cx: &mut TestAppContext) {
    in_both_views(cx, |mode, workbench, cx| {
        press(cx, "tab");
        enter(cx);
        assert!(!view(workbench, cx).unwrap().sending, "{mode}");
        assert_back_on_the_draft(mode, workbench, cx);
        assert!(cx.debug_bounds("conflict-compare").is_some(), "{mode}");
    });
}

#[gpui::test]
fn a_choice_waits_for_the_disk_text_to_be_on_screen_and_leaves_the_view(cx: &mut TestAppContext) {
    in_both_panes(cx, |mode, workbench, cx| {
        click(cx, "conflict-compare", 1);
        click(cx, "conflict-keep-draft", 1);
        assert!(
            !view(workbench, cx).unwrap().sending,
            "{mode}: nothing to name"
        );
        tell(workbench, cx, vec![disk_page(2)]);
        click(cx, "conflict-keep-draft", 1);
        assert!(view(workbench, cx).unwrap().sending, "{mode}");
        assert_back_on_the_draft(mode, workbench, cx);
    });
}

#[gpui::test]
fn the_disk_version_is_chosen_from_its_view_after_the_question(cx: &mut TestAppContext) {
    in_both_views(cx, |mode, workbench, cx| {
        click(cx, "conflict-use-disk", 1);
        assert!(disk(workbench, cx).is_some(), "{mode}: still to be read");
        press(cx, "escape");
        assert!(
            disk(workbench, cx).is_some(),
            "{mode}: Escape is the question's"
        );
        click(cx, "conflict-use-disk", 1);
        click(cx, "conflict-confirm", 1);
        assert!(view(workbench, cx).unwrap().sending, "{mode}");
        assert!(disk(workbench, cx).is_none(), "{mode}");
    });
}

#[gpui::test]
fn a_read_that_failed_is_said_and_asked_again(cx: &mut TestAppContext) {
    in_both_panes(cx, |mode, workbench, cx| {
        click(cx, "conflict-compare", 1);
        let failed = Event::Editor(EditorEvent::Failed(Failure::Disk {
            request: request(0, EDITOR_VIEWPORT_LINES),
            reason: Some("no answer".into()),
        }));
        tell(workbench, cx, vec![failed]);
        assert!(cx.debug_bounds("conflict-disk-failed").is_some(), "{mode}");
        press(cx, "tab");
        press(cx, "tab");
        enter(cx);
        assert!(cx.debug_bounds("conflict-disk-failed").is_none(), "{mode}");
        tell(workbench, cx, vec![disk_page(1)]);
        assert!(cx.debug_bounds("conflict-disk-line-1").is_some(), "{mode}");
        assert!(!text_has_keyboard(workbench, cx), "{mode}");
    });
}

#[gpui::test]
fn the_view_goes_when_the_conflict_ends_elsewhere(cx: &mut TestAppContext) {
    in_both_views(cx, |mode, workbench, cx| {
        tell(workbench, cx, vec![taken_elsewhere()]);
        assert!(text_has_keyboard(workbench, cx), "{mode}");
        assert!(cx.debug_bounds("conflict-disk-text").is_none(), "{mode}");
    });
}

#[gpui::test]
fn presenting_takes_the_place_of_the_disk_text(cx: &mut TestAppContext) {
    let (workbench, cx) = in_conflict(cx, "writing");
    open(&workbench, cx, 2);
    cx.update(|_, cx| workbench.update(cx, |this, cx| this.present("t", cx)));
    tell(&workbench, cx, Vec::new());
    assert_back_on_the_draft("writing", &workbench, cx);
}

#[gpui::test]
fn the_arrows_and_the_page_keys_scroll_the_disk_text(cx: &mut TestAppContext) {
    let (workbench, cx) = in_conflict(cx, "editor");
    open(&workbench, cx, 500);
    assert!(cx.debug_bounds("conflict-disk-line-1").is_some());
    press(cx, "pagedown");
    assert!(
        cx.debug_bounds("conflict-disk-line-1").is_none(),
        "scrolled"
    );
    press(cx, "pageup");
    assert!(cx.debug_bounds("conflict-disk-line-1").is_some());
    for _ in 0..3 {
        press(cx, "down");
    }
    assert!(cx.debug_bounds("conflict-disk-line-1").is_none());
    assert!(draft_untouched(&workbench, cx));
}

#[gpui::test]
fn an_engine_that_takes_no_choice_still_shows_the_disk_text(cx: &mut TestAppContext) {
    for mode in super::tests::PANES {
        let (workbench, cx) = super::tests::in_conflict_with(cx, mode, Vec::new());
        press(cx, "f6");
        enter(cx);
        tell(&workbench, cx, vec![disk_page(1)]);
        assert!(cx.debug_bounds("conflict-disk-line-1").is_some(), "{mode}");
        assert!(cx.debug_bounds("conflict-keep-draft").is_none(), "{mode}");
    }
}

#[gpui::test]
fn popup_menu_keeps_keyboard_navigation_while_comparing_conflict_disk_view(
    cx: &mut TestAppContext,
) {
    use crate::{destination::Destination, open_menu::Menu, views::menus::active_row};

    let open_and_step_down = |workbench: &Entity<Workbench>, cx: &mut VisualTestContext| {
        cx.update(|_, cx| workbench.update(cx, |this, cx| this.toggle_menu(Menu::NewPane, cx)));
        tell(workbench, cx, Vec::new());
        press(cx, "down");
        assert_eq!(cx.update(|_, cx| active_row(cx)), Some(0));
    };

    let (workbench, cx) = in_conflict(cx, "editor");
    open(&workbench, cx, 2);
    open_and_step_down(&workbench, cx);
    press(cx, "enter");
    cx.read(|cx| {
        let this = workbench.read(cx);
        assert!(!this.menus.any_open() && this.start_shown());
    });

    cx.update(|_, cx| {
        workbench.update(cx, |this, cx| {
            this.close_start(cx);
            this.select_destination(Destination::Tasks, cx);
        });
    });
    open_and_step_down(&workbench, cx);
}
