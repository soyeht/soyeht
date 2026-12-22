//! "Choose a folder" of another machine: the sheet over the window with the folder that machine
//! listed, its folders, and the way up and into them (`folder_flow`). The paths and names are
//! shown as that machine writes them.

use super::{
    cards::Role,
    menus::{label_cell, row_chevron, row_frame},
    prelude::*,
    sheet::{self, role_button},
    trust_prompt::sheet_extent,
    ui::{caption, grow, pressable},
};
use crate::folder_flow::{self, FolderChoice};
use crate::shortcuts;
use crate::theme::{Palette, desktop, menu, space, type_scale};
use gpui::uniform_list;
use soyeht_client::{folder_picker::Row, machines::scrub};
use soyeht_protocol::client_policy::{
    CANCEL, FOLDER_PICKER_CHOOSE, FOLDER_PICKER_CUT, FOLDER_PICKER_EMPTY, FOLDER_PICKER_HINT,
    FOLDER_PICKER_HINT_EMPTY, FOLDER_PICKER_LOADING, FOLDER_PICKER_MACHINE, FOLDER_PICKER_TITLE,
    FOLDER_PICKER_UP, TRY_AGAIN,
};

/// The sheet while the picker is open, drawn over the whole window.
pub(super) fn sheet(
    workbench: &Workbench,
    cx: &mut Context<Workbench>,
    palette: &'static Palette,
) -> Option<AnyElement> {
    let choice = workbench.folder_choice.as_ref()?;
    let extent = sheet_extent((workbench.window.width, workbench.window.height));
    let close = close_button("folder-picker-close", palette)
        .debug_selector(|| "folder-picker-close".to_owned())
        .on_click(cx.listener(|this, _: &ClickEvent, _, cx| folder_flow::close(this, cx)));
    let name = scrub(&workbench.machines.in_view_name());
    let machine = FOLDER_PICKER_MACHINE.replace("{machine}", &name);
    // As tall as the list wants, and shorter in a window that has not the room.
    let list = column()
        .h(px(desktop::FOLDER_LIST_HEIGHT))
        .min_h_0()
        .child(folder_list(choice, palette, cx));
    let card = sheet::panel(palette, "folder-picker", extent)
        .debug_selector(|| "folder-picker".to_owned())
        .child(sheet::header(palette, FOLDER_PICKER_TITLE, machine, close))
        .child(where_line(choice, palette, cx))
        .child(list)
        .child(note(choice, palette))
        .child(footer(choice, palette, cx));
    Some(
        sheet::centered_layer(palette)
            .id("folder-picker-overlay")
            .occlude()
            .child(card)
            .into_any_element(),
    )
}

/// The way up, and the folder shown. A path too long keeps its end.
fn where_line(
    choice: &FolderChoice,
    palette: &'static Palette,
    cx: &mut Context<Workbench>,
) -> Div {
    let listing = choice.picker().listing();
    let can_go_up =
        !choice.picker().loading() && listing.is_some_and(|listing| listing.parent.is_some());
    let up = pressable(
        role_button(palette, "folder-picker-up".into(), Role::Secondary)
            .debug_selector(|| "folder-picker-up".to_owned()),
        can_go_up,
        cx,
        folder_flow::up,
    )
    .child(icon(Icon::ArrowUp, desktop::INLINE_GLYPH, palette.ink))
    .child(FOLDER_PICKER_UP);
    let path = listing
        .map(|listing| scrub(&listing.path))
        .unwrap_or_default();
    row().gap(px(space::X10)).child(up).child(
        grow()
            .overflow_hidden()
            .whitespace_nowrap()
            .text_ellipsis_start()
            .child(SharedString::from(path)),
    )
}

/// The rows of the folder shown (the other roots and its folders), or why there are none.
fn folder_list(
    choice: &FolderChoice,
    palette: &'static Palette,
    cx: &mut Context<Workbench>,
) -> AnyElement {
    if choice.picker().listing().is_none() {
        return match choice.picker().failure() {
            Some(why) => column()
                .gap(px(space::X8))
                .items_start()
                .child(
                    caption(palette)
                        .debug_selector(|| "folder-picker-failed".to_owned())
                        .child(why),
                )
                .child(
                    pressable(
                        role_button(palette, "folder-picker-again".into(), Role::Secondary)
                            .debug_selector(|| "folder-picker-again".to_owned()),
                        true,
                        cx,
                        folder_flow::again,
                    )
                    .child(TRY_AGAIN),
                )
                .into_any_element(),
            None => caption(palette)
                .debug_selector(|| "folder-picker-loading".to_owned())
                .child(FOLDER_PICKER_LOADING)
                .into_any_element(),
        };
    }
    if choice.picker().rows() == 0 {
        return caption(palette)
            .debug_selector(|| "folder-picker-empty".to_owned())
            .child(FOLDER_PICKER_EMPTY)
            .into_any_element();
    }
    let drawn = cx.processor(|this, range, _, cx| rows(this, range, cx));
    uniform_list("folder-picker-list", choice.picker().rows(), drawn)
        .size_full()
        .track_scroll(choice.scroll())
        .into_any_element()
}

/// The rows of the list that are on screen.
fn rows(
    workbench: &Workbench,
    range: std::ops::Range<usize>,
    cx: &mut Context<Workbench>,
) -> Vec<AnyElement> {
    let palette = workbench.theme.palette();
    let Some(picker) = workbench
        .folder_choice
        .as_ref()
        .map(|choice| choice.picker())
    else {
        return Vec::new();
    };
    range
        .filter_map(|at| Some((at, picker.at(at)?)))
        .map(|(at, to)| folder_row(at, to, at == picker.row(), palette, cx))
        .collect()
}

fn folder_row(
    at: usize,
    to: Row,
    highlighted: bool,
    palette: &'static Palette,
    cx: &mut Context<Workbench>,
) -> AnyElement {
    row_frame(
        palette,
        &format!("folder-{at}"),
        (menu::ROW_HEIGHT, highlighted, true),
    )
    .debug_selector(move || format!("folder-row-{at}"))
    .w_full()
    // The row the keyboard is on has the hover fill, as in the needs-you picker.
    .when(highlighted, |frame| frame.bg(rgb(palette.hover)))
    .own_press()
    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| folder_flow::enter(this, at, cx)))
    .child(icon(Icon::Folder, desktop::INLINE_GLYPH, palette.secondary))
    .child(label_cell(
        scrub(match to {
            Row::Root(path) => path,
            Row::Folder(name) => name,
        })
        .into(),
    ))
    .child(row_chevron(palette))
    .into_any_element()
}

/// One line under the list: why the folder asked for is not shown, that one is on its way, that
/// the list is not whole, or the keys.
fn note(choice: &FolderChoice, palette: &Palette) -> Div {
    let listed = choice.picker().listing();
    let failed = listed.and(choice.picker().failure());
    // Where there is no folder to open, the keys named are the one that chooses.
    let empty = listed.is_some() && choice.picker().rows() == 0;
    let keys = if empty {
        FOLDER_PICKER_HINT_EMPTY
    } else {
        FOLDER_PICKER_HINT
    };
    let words = match failed {
        Some(why) => why.to_owned(),
        None if listed.is_some() && choice.picker().loading() => FOLDER_PICKER_LOADING.to_owned(),
        None if listed.is_some_and(|listing| listing.truncated) => FOLDER_PICKER_CUT.to_owned(),
        None => keys.replace("{shortcut}", &shortcuts::CREATE_TASK.label()),
    };
    caption(palette)
        .text_size(px(type_scale::SMALL))
        .when(empty, |line| {
            line.debug_selector(|| "folder-picker-no-folder-keys".to_owned())
        })
        .when(failed.is_some(), |line| {
            line.text_color(rgb(palette.warning()))
                .debug_selector(|| "folder-picker-failed".to_owned())
        })
        .child(SharedString::from(words))
}

fn footer(choice: &FolderChoice, palette: &'static Palette, cx: &mut Context<Workbench>) -> Div {
    let cancel = pressable(
        role_button(palette, "folder-picker-cancel".into(), Role::Secondary)
            .debug_selector(|| "folder-picker-cancel".to_owned()),
        true,
        cx,
        folder_flow::close,
    )
    .child(CANCEL);
    let choose = pressable(
        role_button(palette, "folder-picker-choose".into(), Role::Primary)
            .debug_selector(|| "folder-picker-choose".to_owned()),
        choice.picker().folder().is_some(),
        cx,
        folder_flow::choose,
    )
    .child(FOLDER_PICKER_CHOOSE);
    row()
        .justify_end()
        .gap(px(space::X8))
        .child(cancel)
        .child(choose)
}
