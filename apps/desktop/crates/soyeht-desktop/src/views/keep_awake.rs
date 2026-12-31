//! The switch that keeps the computer awake for the agents (contract 27): a button at the top
//! right of the window, the popover it opens with the switch, the battery floor and why the lock
//! is let go, and the same two settings in the Setup panel of Preferences.
//!
//! What each of them says is decided by `soyeht_client::keep_awake::View`, so the button, the
//! popover and Preferences never disagree. These are plain functions of the workbench, as a press
//! only asks the replica what to send (`KeepAwake::ask`, `choose_floor`).

use super::{
    menus,
    prelude::*,
    switch_popover::{warning_row, well_row},
    ui::{HoverFill, hint, section, top_bar_button},
};
use crate::{
    open_menu::Menu,
    theme::{Palette, desktop, layout, menu, pane_interior, radius, space},
};
use gpui::{Anchor, prelude::FluentBuilder};
use soyeht_client::{
    Command,
    keep_awake::{Look, View, floor_label, floors, text},
};

/// Where a control is drawn, so that the popover and Preferences never share an element id.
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

/// The controls answer only on a live connection that has read the state; before that, and while
/// the connection is down, the button, the switch and the floor rows are out of reach.
fn read(workbench: &Workbench) -> (View, bool) {
    let mut view = workbench.state.keep_awake.view();
    let reachable =
        view.loaded && workbench.state.connection == soyeht_client::Connection::Connected;
    view.can_change &= reachable;
    (view, reachable)
}

/// The button at the top right of the window and, while it is open, its popover. It reads on only
/// while the engine holds the lock, in the warning color while it waits for a reason to end, and
/// off otherwise.
pub(super) fn button(
    palette: &'static Palette,
    workbench: &mut Workbench,
    cx: &mut Context<Workbench>,
) -> AnyElement {
    let (view, reachable) = read(workbench);
    if !reachable && workbench.menus.is_open(&Menu::KeepAwake) {
        workbench.menus.close();
        super::top_bar::notify_after_draw(cx);
    }
    let open = reachable && workbench.menus.is_open(&Menu::KeepAwake);
    let (tone, face) = match view.look {
        Look::On => (palette.accent, true),
        Look::Waiting => (palette.warning(), true),
        Look::Off => (palette.secondary, false),
    };
    let tip = view.line.clone().unwrap_or_else(|| text::TITLE.to_owned());
    let body = open.then(|| popover(palette, &view, reachable, cx));
    let pressed = top_bar_button(radius::PILL, layout::TOP_BAR_CONTROL_HEIGHT)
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
    let below = (
        layout::TOP_BAR_CONTROL_HEIGHT,
        layout::TOP_BAR_CONTROL_HEIGHT + space::X6,
    );
    div()
        .relative()
        .flex_none()
        .child(pressed)
        .children(body.map(|body| {
            let height = desktop::SWITCH_POPOVER_MAXIMUM_HEIGHT;
            menus::popup_up_to(palette, Anchor::TopRight, below, height, body, cx)
        }))
        .into_any_element()
}

/// The popover: the title with the switch, what it does, why it is paused, the floor and the notes
/// about the lid and the battery.
fn popover(
    palette: &'static Palette,
    view: &View,
    reachable: bool,
    cx: &mut Context<Workbench>,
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
        .child(power_switch(Place::Popover, view, palette, cx));
    column()
        .w(px(desktop::KEEP_AWAKE_POPOVER_WIDTH - 2.0 * menu::PADDING))
        .gap(px(space::X4))
        .child(header)
        .child(menus::note(palette, text::HELP))
        .children(status_line(view, palette))
        .children(floor_choices(palette, view, reachable, Place::Popover, cx))
        .children(notes(view, palette))
}

/// The Setup panel's block: the switch, what it does, why it is paused, the floor and the notes.
pub(super) fn setup_section(
    palette: &'static Palette,
    workbench: &Workbench,
    cx: &mut Context<Workbench>,
) -> Div {
    let (view, reachable) = read(workbench);
    let toggle = well_row(palette)
        .py(px(space::X6))
        .gap(px(space::X10))
        .child(div().flex_1().min_w_0().child(text::TITLE))
        .child(power_switch(Place::Preferences, &view, palette, cx));
    section(palette, text::TITLE, text::HELP)
        .child(toggle)
        .children(status_line(&view, palette))
        .child(column().gap(px(space::X2)).children(floor_choices(
            palette,
            &view,
            reachable,
            Place::Preferences,
            cx,
        )))
        .children(notes(&view, palette))
}

/// The switch itself: its capsule says the look, and a press moves it, unless the engine has not
/// answered yet or cannot hold a lock here.
fn power_switch(
    place: Place,
    view: &View,
    palette: &'static Palette,
    cx: &mut Context<Workbench>,
) -> AnyElement {
    let tone = match view.look {
        Look::Waiting => palette.warning(),
        _ => palette.accent,
    };
    let (on, can_change) = (view.on, view.can_change);
    let control = row()
        .id(place.key("switch"))
        .child(super::controls::toned_switch(on, tone, palette));
    if !can_change {
        return control
            .opacity(pane_interior::DISABLED_OPACITY)
            .into_any_element();
    }
    control
        .cursor_pointer()
        .own_press()
        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
            if let Some(command) = this.state.keep_awake.ask(!on) {
                this.send_telling(Command::KeepAwake(command));
                cx.notify();
            }
        }))
        .into_any_element()
}

/// The heading of the floor and one row for each choice, the chosen one checked.
fn floor_choices(
    palette: &'static Palette,
    view: &View,
    reachable: bool,
    place: Place,
    cx: &mut Context<Workbench>,
) -> Vec<AnyElement> {
    let rows = floors().iter().map(|&percent| {
        let key = place.key(&format!("floor-{percent}"));
        let row = menus::choice(palette, &key, floor_label(percent), percent == view.floor);
        if !reachable || !view.can_choose_floor {
            return row
                .opacity(pane_interior::DISABLED_OPACITY)
                .into_any_element();
        }
        menus::on_pick(row, cx, move |this, cx| {
            if let Some(command) = this.state.keep_awake.choose_floor(percent) {
                this.send_telling(Command::KeepAwake(command));
                cx.notify();
            }
        })
    });
    let heading = menus::heading(palette, text::BATTERY_FLOOR_TITLE).into_any_element();
    std::iter::once(heading).chain(rows).collect()
}

/// Why the lock is let go, or that it failed or cannot be held.
fn status_line(view: &View, palette: &Palette) -> Option<AnyElement> {
    let line = view.line.as_ref()?;
    if view.look != Look::Waiting {
        return Some(menus::note(palette, line.clone()).into_any_element());
    }
    let said = div()
        .flex_1()
        .min_w_0()
        .child(SharedString::from(line.clone()));
    Some(
        warning_row(palette)
            .items_start()
            .px(px(space::X10))
            .py(px(space::X4))
            .child(said)
            .into_any_element(),
    )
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
