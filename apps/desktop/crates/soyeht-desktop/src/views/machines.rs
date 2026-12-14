//! The machines of the window (contract 22): the button of the top bar that names the machine in
//! view and opens the list of machines with their workspaces, and the stage a machine shows while
//! it has no workspace to show. What each state says is `soyeht_client::machines::Presence`.

use super::{
    menus,
    ui::{ChromeBold, Typeface, column, hint, icon, id, top_bar_button},
};
use crate::{
    assets::Icon,
    open_menu::Menu,
    theme::{Palette, desktop, elevation, glyph, layout, radius, space, type_scale},
    workbench::{Workbench, machines::Row},
};
use gpui::{
    Anchor, AnyElement, ClickEvent, Context, Div, InteractiveElement, IntoElement, ParentElement,
    SharedString, StatefulInteractiveElement, Styled, div, prelude::FluentBuilder, px, rgb,
};
use soyeht_protocol::client_policy::{MACHINE_ENGINE_CHANGED_CONFIRM, TRY_AGAIN};

impl Workbench {
    /// The button that names the machine in view and opens the list of machines. A window with no
    /// machine but this computer looks as it always did: it has none.
    pub(super) fn machines_button(
        &mut self,
        palette: &'static Palette,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !self.machines.has_remote() {
            return None;
        }
        let open = self.menus.is_open(&Menu::Machines);
        let rows = if open {
            self.machine_rows(palette, cx)
        } else {
            Vec::new()
        };
        let name = self.machines.in_view_name();
        let away = self
            .machines
            .presence()
            .is_some_and(|presence| !presence.is_connected());
        let button = top_bar_button(
            palette,
            radius::PILL,
            elevation::PILL,
            layout::TOP_BAR_CONTROL_HEIGHT,
        )
        .id("machines")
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
        Some(
            div()
                .relative()
                .flex_none()
                .child(button)
                .when(open, |slot| {
                    slot.child(menus::popup_up_to(
                        palette,
                        Anchor::TopLeft,
                        (0.0, layout::TOP_BAR_CONTROL_HEIGHT + space::X6),
                        desktop::SWITCH_POPOVER_MAXIMUM_HEIGHT,
                        menus::list(rows),
                        cx,
                    ))
                })
                .into_any_element(),
        )
    }

    /// Each machine as a heading, then its workspaces to open, or why it has none to offer.
    fn machine_rows(
        &mut self,
        palette: &'static Palette,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let mut rows = Vec::new();
        for row in self.machines.rows() {
            let title = format!(
                "{}{}",
                row.name,
                if row.in_view { " \u{b7} in view" } else { "" }
            );
            rows.push(menus::heading(palette, &title).into_any_element());
            let workspaces = self.workspaces_of(&row);
            if row.presence.is_connected() || !workspaces.is_empty() {
                for (workspace_id, name) in workspaces {
                    let machine = row.id.clone();
                    let key = id("machine-workspace", &workspace_id);
                    let chosen = row.in_view
                        && self.state.selected_workspace_id().as_deref() == Some(&workspace_id);
                    rows.push(menus::on_pick(
                        menus::item(palette, &key, name, chosen),
                        cx,
                        move |this, cx| this.select_machine_workspace(&machine, &workspace_id, cx),
                    ));
                }
            }
            rows.extend(machine_notes(&row, palette, cx));
        }
        rows
    }

    /// The workspaces the list shows for a machine: those of the one in view, and what a machine
    /// that is not in view last told.
    fn workspaces_of(&self, row: &Row<'_>) -> Vec<(String, String)> {
        let state = if row.in_view {
            Some(&self.state)
        } else {
            self.machines.parked_state(&row.id)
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
}

/// What the person is told of a machine that is not usable, and what they can do about it.
fn machine_notes(
    row: &Row<'_>,
    palette: &'static Palette,
    cx: &mut Context<Workbench>,
) -> Vec<AnyElement> {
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
        notes.push(menus::on_pick(
            menus::item(
                palette,
                &id("machine-again", row.id.as_str()),
                TRY_AGAIN,
                false,
            ),
            cx,
            move |this, cx| this.try_machine_again(&machine, cx),
        ));
    }
    if row.presence.changed_to().is_some() {
        let machine = row.id.clone();
        notes.push(menus::on_pick(
            menus::item(
                palette,
                &id("machine-confirm", row.id.as_str()),
                MACHINE_ENGINE_CHANGED_CONFIRM,
                false,
            ),
            cx,
            move |this, cx| this.confirm_machine(&machine, cx),
        ));
    }
    notes
}

/// A command the person runs once, in the mono face, selectable text in a well of its own.
fn command_line(palette: &Palette, command: &str) -> Div {
    column().child(
        div()
            .mono()
            .px(px(space::X10))
            .py(px(space::X6))
            .rounded(px(radius::COMPACT))
            .bg(rgb(palette.well))
            .text_size(px(type_scale::CAPTION))
            .text_color(rgb(palette.ink))
            .child(SharedString::from(command.to_owned())),
    )
}

/// The mark beside a machine that is not connected.
fn status_dot(palette: &Palette) -> AnyElement {
    div()
        .size(px(desktop::STATUS_DOT))
        .rounded_full()
        .bg(rgb(palette.warning()))
        .into_any_element()
}
