//! The machines of the window (contract 22): the button of the top bar that names the machine in
//! view and opens the list of machines with their workspaces and what each one is told. What each
//! state says is `soyeht_client::machines::Presence`.

use super::{
    menus,
    top_bar::with_list,
    ui::{ChromeBold, Typeface, hint, icon, id, top_bar_button},
};
use crate::{
    assets::Icon,
    open_menu::Menu,
    theme::{Palette, desktop, glyph, layout, radius, space, type_scale},
    workbench::{
        Workbench,
        machines::{self, Row},
    },
};
use gpui::{
    Anchor, AnyElement, ClickEvent, Context, Div, InteractiveElement, IntoElement, ParentElement,
    SharedString, StatefulInteractiveElement, Styled, div, px, rgb,
};
use soyeht_protocol::client_policy::{MACHINE_ENGINE_CHANGED_CONFIRM, TRY_AGAIN};

/// The dot that marks something not as it should be: a connection that is not up.
pub(super) fn status_dot(palette: &Palette) -> Div {
    div()
        .size(px(desktop::STATUS_DOT))
        .rounded_full()
        .bg(rgb(palette.warning()))
}

/// The button that names the machine in view and opens the list of machines. A window with no
/// machine but this computer looks as it always did: it has none.
pub(super) fn machines_button(
    palette: &'static Palette,
    window: &mut Workbench,
    cx: &mut Context<Workbench>,
) -> Option<AnyElement> {
    if !window.machines.has_remote() {
        return None;
    }
    let open = window.menus.is_open(&Menu::Machines);
    let rows = if open {
        machine_rows(window, cx, palette)
    } else {
        Vec::new()
    };
    let name = window.machines.in_view_name();
    let away = window
        .machines
        .presence()
        .is_some_and(|presence| !presence.is_connected());
    let button = top_bar_button(radius::PILL, layout::TOP_BAR_CONTROL_HEIGHT)
        .id("machines")
        .bg(rgb(palette.face))
        .w_auto()
        .min_w(px(layout::TOP_BAR_CONTROL_HEIGHT))
        .px(px(space::X12))
        .gap(px(space::X6))
        .cursor_pointer()
        .chrome_bold(type_scale::CAPTION)
        .text_color(rgb(palette.ink))
        .tooltip(hint("Machines", palette))
        .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.toggle_menu(Menu::Machines, cx)))
        .child(icon(Icon::Cpu, glyph::TOP_BAR_NEW_PANE, palette.ink))
        .child(SharedString::from(name))
        .children(away.then(|| status_dot(palette)));
    let anchor = Anchor::TopLeft;
    let size = (0.0, desktop::SWITCH_POPOVER_MAXIMUM_HEIGHT);
    Some(with_list(palette, open, anchor, size, rows, cx, button))
}

/// Each machine as a heading, then its workspaces to open, or why it has none to offer.
fn machine_rows(
    window: &Workbench,
    cx: &mut Context<Workbench>,
    palette: &Palette,
) -> Vec<AnyElement> {
    let mut rows = Vec::new();
    for row in window.machines.rows() {
        let title = format!(
            "{}{}",
            row.name,
            if row.in_view { " \u{b7} in view" } else { "" }
        );
        rows.push(menus::heading(palette, &title).into_any_element());
        for (workspace_id, name) in workspaces_of(window, &row) {
            let machine = row.id.clone();
            let chosen = row.in_view
                && window.state.selected_workspace_id().as_deref() == Some(&workspace_id);
            let open = move |this: &mut Workbench, cx: &mut Context<Workbench>| {
                machines::open_workspace(this, &machine, &workspace_id, cx)
            };
            rows.push(pick(
                palette,
                "workspace",
                &row,
                name,
                Some(chosen),
                cx,
                open,
            ));
        }
        rows.extend(machine_notes(&row, cx, palette));
    }
    rows
}

/// The workspaces the list shows for a machine: those of the one in view, and what a machine
/// that is not in view last told.
fn workspaces_of(window: &Workbench, row: &Row<'_>) -> Vec<(String, String)> {
    let state = if row.in_view {
        Some(&window.state)
    } else {
        window.machines.parked_state(&row.id)
    };
    state
        .map(|state| {
            state
                .workspaces()
                .iter()
                .map(|workspace| (workspace.workspace_id.clone(), workspace.name.clone()))
                .collect()
        })
        .unwrap_or_default()
}

/// What the person is told of a machine that is not usable, and what they can do about it.
fn machine_notes(row: &Row<'_>, cx: &mut Context<Workbench>, palette: &Palette) -> Vec<AnyElement> {
    let mut notes = Vec::new();
    if let Some(words) = row.presence.words() {
        notes.push(menus::note(palette, words).into_any_element());
        if let Some(kind) = row.presence.kind() {
            notes.push(menus::note(palette, kind).into_any_element());
        }
    }
    if let Some(command) = row.presence.command(row.target.as_ref()) {
        notes.push(command_line(palette, &command).into_any_element());
    }
    if row.presence.waits_for_person() {
        let machine = row.id.clone();
        let again = move |this: &mut Workbench, cx: &mut Context<Workbench>| {
            machines::try_again(this, &machine, cx)
        };
        notes.push(pick(palette, "again", row, TRY_AGAIN, None, cx, again));
    }
    if row.presence.changed_to().is_some() {
        let machine = row.id.clone();
        let confirm = move |this: &mut Workbench, cx: &mut Context<Workbench>| {
            machines::confirm(this, &machine, cx)
        };
        let text = MACHINE_ENGINE_CHANGED_CONFIRM;
        notes.push(pick(palette, "confirm", row, text, None, cx, confirm));
    }
    notes
}

/// A row of a machine's list that runs `run` when it is picked: a choice of the list, checked or
/// not, when `chosen` is given, else a plain row.
fn pick(
    palette: &Palette,
    kind: &str,
    row: &Row<'_>,
    text: impl Into<SharedString>,
    chosen: Option<bool>,
    cx: &mut Context<Workbench>,
    run: impl Fn(&mut Workbench, &mut Context<Workbench>) + 'static,
) -> AnyElement {
    let key = id(&format!("machine-{kind}"), row.id.as_str());
    let frame = match chosen {
        Some(chosen) => menus::choice(palette, &key, text, chosen),
        None => menus::item(palette, &key, text),
    };
    menus::on_pick(frame, cx, run)
}

/// A command the person runs once, in the mono face, in a well of its own.
fn command_line(palette: &Palette, command: &str) -> Div {
    menus::note(palette, SharedString::from(command.to_owned()))
        .mono()
        .rounded(px(radius::COMPACT))
        .bg(rgb(palette.well))
        .text_color(rgb(palette.ink))
}
