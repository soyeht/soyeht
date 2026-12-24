//! The disk text of a file in conflict, read-only, in place of the text of its pane: a page of
//! lines, the way back to the draft, and the pages before and after it. The banner above holds
//! the choice. The keyboard starts on the lines: the arrows and Page Up and Down scroll them,
//! Escape goes back to the draft, F6 goes to the choice and Tab to the buttons of the view.

use super::{
    super::{
        cards::{Role, button},
        editor::strip,
        prelude::*,
        ui::pressable,
    },
    CHOICES_KEY, ConflictKeys, focus_choices, keyboard_button, keys_of, return_to_text, step_focus,
};
use crate::theme::{Palette, control, editor, fonts, space};
use gpui::{
    FocusHandle, KeyDownEvent, ListHorizontalSizingBehavior, ScrollStrategy, Window,
    transparent_black, uniform_list,
};
use soyeht_client::editor::{DiskView, EditorFile};
use soyeht_protocol::client_policy::{
    EDITOR_CONFLICT_EARLIER_LINES, EDITOR_CONFLICT_LATER_LINES, EDITOR_CONFLICT_LOADING_DISK,
    EDITOR_CONFLICT_ON_DISK, EDITOR_CONFLICT_RETURN, TRY_AGAIN,
};

/// Opens the view, with the keyboard on its lines.
pub(super) fn open_disk(this: &mut Workbench, pane_id: &str, cx: &mut Context<Workbench>) {
    if let Some(file) = this.state.editors.file_of_pane_mut(pane_id) {
        file.compare();
    }
    this.state.focus_pane(pane_id);
    this.announce_focus();
    this.field_request = Some(keys_of(this, pane_id, cx).text);
    cx.notify();
}

fn close_disk(this: &mut Workbench, pane_id: &str, cx: &mut Context<Workbench>) {
    if let Some(file) = this.state.editors.file_of_pane_mut(pane_id) {
        file.close_compare();
    }
    return_to_text(this, pane_id, cx);
}

/// Does `step` on the file of the pane: a page before or after, or another try.
fn step_disk(
    this: &mut Workbench,
    pane_id: &str,
    step: fn(&mut EditorFile),
    cx: &mut Context<Workbench>,
) {
    if let Some(file) = this.state.editors.file_of_pane_mut(pane_id) {
        step(file);
    }
    let scroll = keys_of(this, pane_id, cx).scroll;
    scroll.scroll_to_item(0, ScrollStrategy::Top);
    cx.notify();
}

/// The view of the disk text of the pane's file, while it is open.
pub(in crate::views) fn disk_view(
    this: &mut Workbench,
    (palette, pane_id): (&'static Palette, &str),
    cx: &mut Context<Workbench>,
) -> Option<AnyElement> {
    let file = this.state.editors.file_of_pane_mut(pane_id)?;
    let view = file.disk_view()?;
    // The page it lacks is asked for as it is drawn.
    let asked = file.compare_sync();
    this.run_effects(asked);
    let keys = keys_of(this, pane_id, cx);
    let owner = pane_id.to_owned();
    let step = |step: fn(&mut EditorFile)| {
        let owner = owner.clone();
        move |this: &mut Workbench, cx: &mut Context<Workbench>| step_disk(this, &owner, step, cx)
    };
    let header = bar(palette)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .font_weight(FontWeight::EXTRA_BOLD)
                .child(EDITOR_CONFLICT_ON_DISK),
        )
        .child({
            let owner = owner.clone();
            let back = view_button(
                ("conflict-back", pane_id, EDITOR_CONFLICT_RETURN),
                (&keys.back, "conflict-back"),
                palette,
            );
            pressable(back, true, cx, move |this, cx| close_disk(this, &owner, cx))
        });
    let earlier = view.earlier.then(|| {
        let earlier = view_button(
            ("conflict-earlier", pane_id, EDITOR_CONFLICT_EARLIER_LINES),
            (&keys.earlier, "conflict-earlier"),
            palette,
        );
        bar(palette).child(pressable(
            earlier,
            true,
            cx,
            step(EditorFile::earlier_disk_lines),
        ))
    });
    let later = view.later.then(|| {
        let later = view_button(
            ("conflict-later", pane_id, EDITOR_CONFLICT_LATER_LINES),
            (&keys.later, "conflict-later"),
            palette,
        );
        bar(palette).child(pressable(
            later,
            true,
            cx,
            step(EditorFile::later_disk_lines),
        ))
    });
    let failure = view.failure.as_ref().map(|reason| {
        let again = view_button(
            ("conflict-again", pane_id, TRY_AGAIN),
            (&keys.again, "conflict-again"),
            palette,
        );
        bar(palette)
            .debug_selector(|| "conflict-disk-failed".to_owned())
            .child(icon(
                Icon::Alert,
                crate::theme::glyph::CHEVRON,
                palette.danger(),
            ))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(SharedString::from(reason.clone())),
            )
            .child(pressable(again, true, cx, step(EditorFile::retry_disk)))
    });
    let pane = pane_id.to_owned();
    Some(
        column()
            .id(id("conflict-disk-view", pane_id))
            .flex_1()
            .min_w_0()
            .min_h_0()
            .on_key_down(cx.listener(move |this, event, window, cx| {
                view_key(this, (&pane, event), window, cx);
            }))
            .child(header)
            .children(earlier)
            .child(lines(&view, &keys, (palette, pane_id)))
            .children(later)
            .children(failure)
            .into_any_element(),
    )
}

/// A line of the view that holds a heading, a message or a button.
fn bar(palette: &Palette) -> Div {
    strip(palette).justify_end()
}

fn view_button(
    (kind, pane_id, text): (&str, &str, &'static str),
    focus: (&FocusHandle, &'static str),
    palette: &'static Palette,
) -> gpui::Stateful<Div> {
    let button = button(id(kind, pane_id), Role::Secondary, text, palette);
    keyboard_button(button, focus, palette)
}

/// The lines of the page, which only scroll: nothing here takes text.
fn lines(
    view: &DiskView,
    keys: &ConflictKeys,
    (palette, pane_id): (&'static Palette, &str),
) -> AnyElement {
    let area = div()
        .id(id("conflict-disk-text", pane_id))
        .flex_1()
        .min_h_0()
        .border(px(control::FOCUS_WIDTH))
        .border_color(transparent_black())
        .track_focus(&keys.text)
        .focus(|style| style.border_color(rgb(palette.accent)))
        .debug_selector(|| "conflict-disk-text".to_owned());
    let Some((first, page)) = view.page.clone() else {
        let waiting = view.failure.is_none().then(|| {
            div()
                .p(px(space::X10))
                .text_color(rgb(palette.secondary))
                .child(EDITOR_CONFLICT_LOADING_DISK)
        });
        return area.children(waiting).into_any_element();
    };
    let longest = (0..page.len())
        .max_by_key(|&line| page[line].chars().count())
        .unwrap_or(0);
    let list = uniform_list(
        id("conflict-disk-lines", pane_id),
        page.len(),
        move |range, _, _| {
            range
                .map(|index| disk_line(first, index, &page[index], palette))
                .collect()
        },
    )
    .size_full()
    .with_width_from_item(Some(longest))
    .with_horizontal_sizing_behavior(ListHorizontalSizingBehavior::Unconstrained)
    .track_scroll(&keys.scroll);
    area.child(list).into_any_element()
}

/// One line, with its number.
fn disk_line(first: u32, index: usize, text: &str, palette: &Palette) -> Div {
    let number = u64::from(first) + index as u64 + 1;
    row()
        .h(px(editor::LINE_HEIGHT))
        .gap(px(editor::TEXT_INSET))
        .font_family(fonts::MONO)
        .text_size(px(editor::FONT_POINT_SIZE))
        .whitespace_nowrap()
        .child(
            div()
                .flex()
                .justify_end()
                .flex_none()
                .w(px(editor::GUTTER_WIDTH))
                .text_color(rgb(palette.muted))
                .child(number.to_string()),
        )
        .child(
            div()
                .flex_none()
                .text_color(rgb(palette.ink))
                .debug_selector(|| format!("conflict-disk-line-{number}"))
                .child(SharedString::from(text.to_owned())),
        )
}

/// A key while the view has the keyboard. None of them changes a text.
fn view_key(
    this: &mut Workbench,
    (pane_id, event): (&str, &KeyDownEvent),
    window: &mut Window,
    cx: &mut Context<Workbench>,
) {
    let modifiers = event.keystroke.modifiers;
    if modifiers.control || modifiers.alt || modifiers.platform {
        return;
    }
    let key = event.keystroke.key.as_str();
    let keys = keys_of(this, pane_id, cx);
    match key {
        "escape" => close_disk(this, pane_id, cx),
        CHOICES_KEY => {
            focus_choices(this, pane_id, window, cx);
        }
        "up" | "down" | "pageup" | "pagedown" => scroll(&keys, key),
        "tab" => {
            let file = this.state.editors.file_of_pane(pane_id);
            if let Some(view) = file.and_then(EditorFile::disk_view) {
                step_focus(&keys.view_buttons(&view), modifiers.shift, window, cx);
            }
        }
        _ => return,
    }
    cx.notify();
    cx.stop_propagation();
}

/// Moves the lines by one, or by what is in view less one.
fn scroll(keys: &ConflictKeys, key: &str) {
    let handle = keys.scroll.0.borrow().base_handle.clone();
    let line = px(editor::LINE_HEIGHT);
    let screen = handle.bounds().size.height - line;
    let by = match key {
        "up" => line,
        "down" => -line,
        "pageup" => screen,
        _ => -screen,
    };
    let mut offset = handle.offset();
    offset.y = (offset.y + by).min(px(0.0)).max(-handle.max_offset().y);
    handle.set_offset(offset);
}
