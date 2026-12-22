//! "Choose a folder" of another machine: the sheet over the window with the folder that machine
//! listed, its folders, and the way up and into them (`folder_flow`). The paths and names are
//! shown as that machine writes them.

use super::{
    cards::Role,
    menus::row_frame,
    prelude::*,
    sheet::{self, role_button},
    trust_prompt::sheet_extent,
    ui::{caption, pressable},
};
use crate::folder_flow::FolderChoice;
use crate::shortcuts;
use crate::theme::{Palette, desktop, menu, space, type_scale};
use gpui::{MouseButton, uniform_list};
use soyeht_client::machines::scrub;
use soyeht_protocol::client_policy::{CANCEL, TRY_AGAIN};

const LOADING: &str = "Reading folders\u{2026}";
const EMPTY: &str = "No folders here.";
const CUT: &str = "Not every folder here is listed.";

impl Workbench {
    pub(super) fn folder_picker_sheet(
        &self,
        cx: &mut Context<Self>,
        palette: &'static Palette,
    ) -> Option<AnyElement> {
        let choice = self.folder_choice.as_ref()?;
        let (width, height) = sheet_extent((self.window.width, self.window.height));
        let header = sheet::header(
            palette,
            "Choose a folder",
            format!("On {}", scrub(&self.machines.in_view_name())),
            close_button("folder-picker-close", palette)
                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.close_folder_picker(cx))),
        );
        let card = sheet::card(palette, "folder-picker")
            .debug_selector(|| "folder-picker".to_owned())
            .w(px(width))
            .max_h(px(height))
            .text_color(rgb(palette.ink))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(header)
            .child(where_line(choice, palette, cx))
            .child(
                // As tall as the list wants, and shorter in a window that has not the room.
                column()
                    .h(px(desktop::FOLDER_LIST_HEIGHT))
                    .min_h_0()
                    .child(folder_list(choice, palette, cx)),
            )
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
}

/// The way up, and the folder shown. A path too long keeps its end.
fn where_line(
    choice: &FolderChoice,
    palette: &'static Palette,
    cx: &mut Context<Workbench>,
) -> Div {
    let listing = choice.picker.listing();
    let can_go_up =
        !choice.picker.loading() && listing.is_some_and(|listing| listing.parent.is_some());
    let up = pressable(
        role_button(palette, "folder-picker-up".into(), Role::Secondary)
            .debug_selector(|| "folder-picker-up".to_owned()),
        can_go_up,
        cx,
        |this, cx| this.folder_up(cx),
    )
    .child(icon(Icon::ArrowUp, desktop::INLINE_GLYPH, palette.ink))
    .child("Up");
    let path = listing
        .map(|listing| scrub(&listing.path))
        .unwrap_or_default();
    row().gap(px(space::X10)).child(up).child(
        div()
            .flex_1()
            .min_w_0()
            .overflow_hidden()
            .whitespace_nowrap()
            .text_ellipsis_start()
            .child(SharedString::from(path)),
    )
}

/// The folders of the folder shown, or why there are none to show.
fn folder_list(
    choice: &FolderChoice,
    palette: &'static Palette,
    cx: &mut Context<Workbench>,
) -> AnyElement {
    let Some(listing) = choice.picker.listing() else {
        return match choice.picker.failure() {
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
                        |this, cx| this.list_home_again(cx),
                    )
                    .child(TRY_AGAIN),
                )
                .into_any_element(),
            None => caption(palette)
                .debug_selector(|| "folder-picker-loading".to_owned())
                .child(LOADING)
                .into_any_element(),
        };
    };
    if listing.folders.is_empty() {
        return caption(palette)
            .debug_selector(|| "folder-picker-empty".to_owned())
            .child(EMPTY)
            .into_any_element();
    }
    let rows = cx
        .processor(|this, range: std::ops::Range<usize>, _, cx| this.folder_picker_rows(range, cx));
    uniform_list("folder-picker-list", listing.folders.len(), rows)
        .size_full()
        .track_scroll(&choice.scroll)
        .into_any_element()
}

impl Workbench {
    /// The rows of the list that are on screen.
    fn folder_picker_rows(
        &self,
        range: std::ops::Range<usize>,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let palette = self.theme.palette();
        let Some(choice) = &self.folder_choice else {
            return Vec::new();
        };
        let Some(listing) = choice.picker.listing() else {
            return Vec::new();
        };
        range
            .filter_map(|at| Some((at, listing.folders.get(at)?)))
            .map(|(at, name)| folder_row(at, name, at == choice.picker.row(), palette, cx))
            .collect()
    }
}

fn folder_row(
    at: usize,
    name: &str,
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
    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.enter_folder(at, cx)))
    .child(icon(Icon::Folder, desktop::INLINE_GLYPH, palette.secondary))
    .child(
        div()
            .flex_1()
            .min_w_0()
            .truncate()
            .child(SharedString::from(scrub(name))),
    )
    .child(icon(
        Icon::ChevronRight,
        desktop::CHEVRON_GLYPH,
        palette.secondary,
    ))
    .into_any_element()
}

/// One line under the list: why the folder asked for is not shown, that one is on its way, that
/// the list is not whole, or the keys.
fn note(choice: &FolderChoice, palette: &Palette) -> Div {
    let listed = choice.picker.listing();
    let failed = listed.and(choice.picker.failure());
    let words = match failed {
        Some(why) => why.to_owned(),
        None if listed.is_some() && choice.picker.loading() => LOADING.to_owned(),
        None if listed.is_some_and(|listing| listing.truncated) => CUT.to_owned(),
        None => format!(
            "Enter opens a folder. {} chooses the one shown.",
            shortcuts::CREATE_TASK.label()
        ),
    };
    caption(palette)
        .text_size(px(type_scale::SMALL))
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
        |this, cx| this.close_folder_picker(cx),
    )
    .child(CANCEL);
    let choose = pressable(
        role_button(palette, "folder-picker-choose".into(), Role::Primary)
            .debug_selector(|| "folder-picker-choose".to_owned()),
        choice.picker.folder().is_some(),
        cx,
        |this, cx| this.choose_listed_folder(cx),
    )
    .child("Choose");
    row()
        .justify_end()
        .gap(px(space::X8))
        .child(cancel)
        .child(choose)
}
