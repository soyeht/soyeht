//! The parts the sheets of the window share (the new-task form, "Trust this folder?"): the flat
//! floating card, its title row with the way to close it, the buttons of its footer, and the layer
//! that dims the window and centers a panel over it.

use super::{
    cards::Role,
    prelude::*,
    trust_prompt::sheet_extent,
    ui::{Typeface, UiSemibold, caption, hairline_box},
};
use crate::{
    neo::{self, Float},
    theme::{Palette, control, radius, space, type_scale},
};
use gpui::MouseButton;

/// The card of a sheet: flat `face` with a hairline and the sheet's shadow, its rows spaced and
/// padded as the Mac's sheets are, and it takes the pointer so nothing under it does.
pub(super) fn card(palette: &'static Palette, key: &'static str) -> gpui::Stateful<Div> {
    neo::floating(palette, Float::Sheet, radius::PANEL)
        .id(key)
        .flex()
        .flex_col()
        .gap(px(space::X16))
        .px(px(space::X24))
        .py(px(space::X20))
        .ui()
        .text_size(px(type_scale::CAPTION))
        .occlude()
}

/// A sheet that holds what is asked of it: `card` of `width`, at most `height` tall, which scrolls
/// when it holds more and keeps the clicks that land on it.
pub(super) fn panel(
    palette: &'static Palette,
    key: &'static str,
    (width, height): (f32, f32),
) -> gpui::Stateful<Div> {
    card(palette, key)
        .w(px(width))
        .max_h(px(height))
        .overflow_y_scroll()
        .text_color(rgb(palette.ink))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
}

/// The title of a sheet, the sentence under it, and the way to close it on the right.
pub(super) fn header(
    palette: &'static Palette,
    title: &'static str,
    subtitle: impl Into<SharedString>,
    close: gpui::Stateful<Div>,
) -> AnyElement {
    row()
        .items_start()
        .gap(px(space::X10))
        .child(
            column()
                .flex_1()
                .min_w_0()
                .gap(px(space::X2))
                .child(div().ui_semibold(type_scale::BODY).child(title))
                .child(caption(palette).child(subtitle.into())),
        )
        .child(close)
        .into_any_element()
}

/// A button of a sheet or a page: 32 high, rounded 8, one weight. The primary one is the answer
/// the surface exists for (ink with a `face` label) and there is one per surface; a secondary one
/// is a hairline with an ink label, and a destructive one the same with the danger red.
pub(super) fn role_button(palette: &Palette, key: SharedString, role: Role) -> gpui::Stateful<Div> {
    let base = match role {
        Role::Primary => div().bg(rgb(palette.ink)).text_color(rgb(palette.face)),
        Role::Secondary => hairline_box(palette).text_color(rgb(palette.ink)),
        Role::Destructive => hairline_box(palette).text_color(rgb(palette.danger())),
    };
    let button = base
        .id(key)
        .h(px(control::HEIGHT))
        .flex()
        .flex_row()
        .items_center()
        .justify_center()
        .gap(px(space::X6))
        .px(px(space::X14))
        .rounded(px(control::RADIUS))
        .ui_semibold(type_scale::CAPTION)
        .cursor_pointer()
        .own_press();
    match role {
        Role::Primary => super::ui::tab_stop(button, true, palette),
        Role::Secondary => super::ui::focus_ring(button, true, palette),
        Role::Destructive => {
            super::ui::refuse_key_repeat(super::ui::focus_ring(button, true, palette))
        }
    }
}

/// A button of a sheet's footer, whose content the caller adds: the primary one or a secondary one.
pub(super) fn button(
    palette: &'static Palette,
    key: SharedString,
    primary: bool,
) -> gpui::Stateful<Div> {
    let role = if primary {
        Role::Primary
    } else {
        Role::Secondary
    };
    role_button(palette, key, role)
}

/// The answers of a sheet: at its foot, on the right, on as many lines as they need.
pub(super) fn footer() -> Div {
    row().flex_wrap().justify_end().gap(px(space::X8))
}

/// A box laid over the whole of its parent.
pub(super) fn cover() -> Div {
    div().absolute().top_0().left_0().size_full()
}

/// The sheet `key` over the whole window, which it dims and keeps every press from: the card that
/// `card` makes in the window's colours for the room a sheet has there.
pub(super) fn over_window(
    workbench: &Workbench,
    key: &'static str,
    card: impl FnOnce(&'static Palette, (f32, f32)) -> gpui::Stateful<Div>,
) -> AnyElement {
    let palette = workbench.theme.palette();
    let extent = sheet_extent((workbench.window.width, workbench.window.height));
    centered_layer(palette)
        .id(key)
        .occlude()
        .child(card(palette, extent))
        .into_any_element()
}

/// A layer over the whole window that dims it and centers what it holds.
pub(super) fn centered_layer(palette: &Palette) -> Div {
    cover()
        .bg(neo::scrim(palette))
        .flex()
        .items_center()
        .justify_center()
}
