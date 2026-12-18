//! The switch that keeps the computer awake for the agents (contract 27): a button at the top
//! right of the window, the popover it opens with the switch, the battery floor and why the lock
//! is let go, and the same two settings in the Setup panel of Preferences.
//!
//! What each of them says is decided by `soyeht_client::keep_awake::View`, so the button, the
//! popover and Preferences never disagree.

use super::{
    menus,
    prelude::*,
    switch_popover::well_row,
    ui::{HoverFill, hint, top_bar_button},
};
use crate::{
    open_menu::Menu,
    theme::{Palette, desktop, layout, menu, pane_interior, radius, space, type_scale},
};
use gpui::{Anchor, prelude::FluentBuilder};
use soyeht_client::keep_awake::{Line, Look, View, floor_label, floors, text};

/// What a press on a control of the popover and of Preferences is named after, so that the two
/// never share an element id.
#[derive(Clone, Copy)]
enum Place {
    Popover,
    Preferences,
}

impl Place {
    fn key(self, name: &str) -> String {
        match self {
            Self::Popover => format!("keep-awake-{name}"),
            Self::Preferences => format!("keep-awake-preferences-{name}"),
        }
    }
}

impl Workbench {
    /// The button at the top right of the window and, while it is open, its popover. It reads on
    /// only while the engine holds the lock, in the warning color while it waits for a reason to
    /// end, and off otherwise.
    pub(super) fn keep_awake_button(
        &mut self,
        connected: bool,
        palette: &'static Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let view = self.state.keep_awake.view();
        let reachable = connected && view.loaded;
        let open = reachable && self.menus.is_open(&Menu::KeepAwake);
        let (tone, face) = match view.look {
            Look::On => (palette.accent, true),
            Look::Paused => (palette.warning(), true),
            Look::Off => (palette.secondary, false),
        };
        let tip = match (&view.line, view.look) {
            (Some(line), Look::Paused) => line.text.clone(),
            _ => text::TITLE.to_owned(),
        };
        let body = open.then(|| self.keep_awake_popover(&view, palette, cx));
        let button = top_bar_button(radius::PILL, layout::TOP_BAR_CONTROL_HEIGHT)
            .id("keep-awake")
            .when(face || open, |button| button.bg(rgb(palette.face)))
            .when(!face && !open, |button| button.hover_fill(palette))
            .when(!reachable, |button| {
                button.opacity(pane_interior::DISABLED_OPACITY)
            })
            .when(reachable, |button| button.cursor_pointer())
            // The tooltip of a button whose popover is open stays under the popover: none then.
            .when(!open, |button| button.tooltip(hint(tip, palette)))
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                if reachable {
                    this.toggle_menu(Menu::KeepAwake, cx);
                }
            }))
            .child(icon(Icon::Coffee, desktop::HEADER_ACTION_GLYPH, tone));
        div()
            .relative()
            .flex_none()
            .child(button)
            .children(body.map(|body| {
                menus::popup_up_to(
                    palette,
                    Anchor::TopRight,
                    (
                        layout::TOP_BAR_CONTROL_HEIGHT,
                        layout::TOP_BAR_CONTROL_HEIGHT + space::X6,
                    ),
                    desktop::SWITCH_POPOVER_MAXIMUM_HEIGHT,
                    body,
                    cx,
                )
            }))
            .into_any_element()
    }

    /// The popover: the title with the switch, what it does, why it is paused, the floor and the
    /// notes about the lid and the battery.
    fn keep_awake_popover(
        &mut self,
        view: &View,
        palette: &'static Palette,
        cx: &mut Context<Self>,
    ) -> Div {
        let header = row()
            .gap(px(space::X8))
            .px(px(space::X10))
            .child(icon(Icon::Coffee, desktop::COMPOSER_GLYPH, palette.accent))
            .child(
                chrome_text(FontWeight::BOLD, desktop::LOOP_PANEL_TITLE_SIZE)
                    .flex_1()
                    .min_w_0()
                    .text_color(rgb(palette.ink))
                    .child(text::TITLE),
            )
            .child(self.power_switch(view, Place::Popover, palette, cx));
        column()
            .w(px(desktop::KEEP_AWAKE_POPOVER_WIDTH - 2.0 * menu::PADDING))
            .gap(px(space::X4))
            .child(header)
            .child(menus::note(palette, text::HELP))
            .children(view.line.as_ref().map(|line| status_line(line, palette)))
            .child(menus::heading(palette, text::BATTERY_FLOOR_TITLE))
            .children(self.floor_rows(view, Place::Popover, palette, cx))
            .children(notes(view, palette))
    }

    /// The Setup panel's block: the switch, what it does, why it is paused, the floor and the
    /// notes.
    pub(super) fn keep_awake_section(
        &self,
        palette: &'static Palette,
        cx: &mut Context<Self>,
    ) -> Div {
        let view = self.state.keep_awake.view();
        let toggle = well_row(palette)
            .py(px(space::X6))
            .gap(px(space::X10))
            .child(div().flex_1().min_w_0().child(text::TITLE))
            .child(self.power_switch(&view, Place::Preferences, palette, cx));
        super::ui::section(palette, text::TITLE, text::HELP)
            .child(toggle)
            .children(view.line.as_ref().map(|line| status_line(line, palette)))
            .child(
                column()
                    .gap(px(space::X2))
                    .child(menus::heading(palette, text::BATTERY_FLOOR_TITLE))
                    .children(self.floor_rows(&view, Place::Preferences, palette, cx)),
            )
            .children(notes(&view, palette))
    }

    /// The switch itself: its capsule says the look, and a press moves it, unless the engine has
    /// not answered yet or cannot hold a lock here.
    fn power_switch(
        &self,
        view: &View,
        place: Place,
        palette: &'static Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let tone = match view.look {
            Look::Paused => palette.warning(),
            _ => palette.accent,
        };
        let (on, can_change) = (view.on, view.can_change);
        let capsule = super::controls::toned_switch(on, tone, palette);
        let control = row().id(place.key("switch")).child(capsule);
        if can_change {
            control
                .cursor_pointer()
                .own_press()
                .on_click(
                    cx.listener(move |this, _: &ClickEvent, _, cx| this.set_keep_awake(!on, cx)),
                )
                .into_any_element()
        } else {
            control
                .opacity(pane_interior::DISABLED_OPACITY)
                .into_any_element()
        }
    }

    /// One row for each choice of the floor, the chosen one checked.
    fn floor_rows(
        &self,
        view: &View,
        place: Place,
        palette: &'static Palette,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        floors()
            .iter()
            .map(|&percent| {
                menus::on_pick(
                    menus::choice(
                        palette,
                        &place.key(&format!("floor-{percent}")),
                        floor_label(percent),
                        percent == view.floor,
                    ),
                    cx,
                    move |this, cx| this.choose_battery_floor(percent, cx),
                )
            })
            .collect()
    }
}

/// Why the lock is let go, or that it failed or cannot be held, in the warning color with its mark.
fn status_line(line: &Line, palette: &Palette) -> AnyElement {
    let tone = if line.problem {
        palette.warning()
    } else {
        palette.secondary
    };
    row()
        .items_start()
        .gap(px(space::X6))
        .px(px(space::X10))
        .py(px(space::X4))
        .text_size(px(type_scale::CONTROL))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(rgb(tone))
        .child(icon(Icon::Alert, desktop::INLINE_GLYPH, tone))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(SharedString::from(line.text.clone())),
        )
        .into_any_element()
}

/// The notes the state calls for: that the lid may still put the computer to sleep, or that a
/// closed lid on a battery drains it.
fn notes(view: &View, palette: &Palette) -> Vec<AnyElement> {
    [view.lid_note, view.battery_note]
        .into_iter()
        .flatten()
        .map(|note| menus::note(palette, note).into_any_element())
        .collect()
}
