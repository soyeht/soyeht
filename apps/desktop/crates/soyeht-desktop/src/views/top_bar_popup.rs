//! The popup buttons of the top bar: the round button that opens a menu or a popover under it, and
//! the tray of the needs-you picker, which counts the agents that wait for the person.

use super::{
    inbox_popover::inbox_popover,
    menus,
    ui::{HoverFill, hint, icon, top_bar_button, waiting_badge},
};
use crate::{
    assets::Icon,
    open_menu::Menu,
    shortcuts,
    theme::{Palette, desktop, glyph, layout, pane_interior, radius, space},
    workbench::Workbench,
};
use gpui::{
    Anchor, AnyElement, ClickEvent, Context, Div, InteractiveElement, IntoElement, ParentElement,
    SharedString, Stateful, StatefulInteractiveElement, Styled, div, prelude::FluentBuilder,
};
use soyeht_client::Connection;

/// The tray that opens the needs-you picker, with the count of the agents that wait for the
/// person on it (contract 24).
pub(super) fn inbox_button(
    wb: &mut Workbench,
    palette: &'static Palette,
    cx: &mut Context<Workbench>,
) -> AnyElement {
    let connected = wb.state.connection == Connection::Connected;
    let open = wb.menus.is_open(&Menu::Inbox);
    let waiting = wb.state.needs_you_count();
    let popover = open.then(|| inbox_popover(palette, wb, cx));
    let button = popup_button(
        palette,
        ("needs-you", Menu::Inbox, Icon::Inbox),
        (
            connected,
            open,
            format!("Needs you ({})", shortcuts::NEEDS_YOU.label()),
        ),
        cx,
    )
    .relative()
    .children((waiting > 0).then(|| {
        div()
            .absolute()
            .top_0()
            .right_0()
            .child(waiting_badge(waiting, palette))
    }));
    with_body(
        palette,
        popover,
        (
            layout::TOP_BAR_CONTROL_HEIGHT,
            desktop::SWITCH_POPOVER_MAXIMUM_HEIGHT,
        ),
        cx,
        button,
    )
}

/// `button` with the popup of `body` beside it while there is one.
pub(super) fn with_body(
    palette: &'static Palette,
    body: Option<Div>,
    (width, max_height): (f32, f32),
    cx: &mut Context<Workbench>,
    button: impl IntoElement,
) -> AnyElement {
    div()
        .relative()
        .flex_none()
        .child(button)
        .children(body.map(|body| {
            menus::popup_up_to(
                palette,
                Anchor::TopRight,
                (width, layout::TOP_BAR_CONTROL_HEIGHT + space::X6),
                max_height,
                body,
                cx,
            )
        }))
        .into_any_element()
}

/// The round button of the top bar that opens `menu`: dimmed and without a pointer while the
/// engine is out of reach, and without a tooltip while `open`.
pub(super) fn popup_button(
    palette: &'static Palette,
    (key, menu, symbol): (&'static str, Menu, Icon),
    (connected, open, note): (bool, bool, impl Into<SharedString>),
    cx: &mut Context<Workbench>,
) -> Stateful<Div> {
    top_bar_button(radius::PILL, layout::TOP_BAR_CONTROL_HEIGHT)
        .id(key)
        .hover_fill(palette)
        .when(!connected, |button| {
            button.opacity(pane_interior::DISABLED_OPACITY)
        })
        .when(connected, |button| button.cursor_pointer())
        // The tooltip of a button whose menu is open stays under the menu's rows: no tooltip then.
        .when(!open, |button| button.tooltip(hint(note, palette)))
        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
            if connected {
                this.toggle_menu(menu.clone(), cx);
            }
        }))
        .child(icon(symbol, glyph::TOP_BAR_NEW_PANE, palette.ink))
}
