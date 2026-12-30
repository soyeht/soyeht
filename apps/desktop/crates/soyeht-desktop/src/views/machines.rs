//! The machines of the window (contract 22): the button of the top bar that names the machine in
//! view and opens the list of machines with their workspaces and what each one is told. What each
//! state says is `soyeht_client::machines::Presence`.

use super::{
    cards::Role,
    menus,
    sheet::role_button,
    ui::{ChromeBold, Typeface, caption, column, empty_state, hint, icon, id, row},
};
use crate::{
    assets::Icon,
    open_menu::Menu,
    theme::{Palette, desktop, glyph, layout, radius, space, type_scale},
    workbench::{
        Workbench,
        machines::{self, Row, unsent},
    },
};
use gpui::{
    Anchor, AnyElement, ClickEvent, Context, Div, InteractiveElement, IntoElement, ParentElement,
    SharedString, StatefulInteractiveElement, Styled, div, px, rgb,
};
use soyeht_client::machines::{MachineId, Presence, RemovalRule};
use soyeht_protocol::client_policy::{
    ENGINE_CONNECTING, MACHINE_AWAY, MACHINE_ENGINE_CHANGED_CONFIRM, MACHINE_LINGER_WARNING,
    TRY_AGAIN,
};

/// The dot that marks something not as it should be: a connection that is not up.
pub(super) fn status_dot(palette: &Palette) -> Div {
    div()
        .size(px(desktop::STATUS_DOT))
        .flex_none()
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
    let button = row()
        .id("machines")
        .rounded(px(radius::PILL))
        .h(px(layout::TOP_BAR_CONTROL_HEIGHT))
        .min_w(px(layout::TOP_BAR_CONTROL_HEIGHT))
        .overflow_hidden()
        .bg(rgb(palette.face))
        .px(px(space::X12))
        .gap(px(space::X6))
        .cursor_pointer()
        .chrome_bold(type_scale::CAPTION)
        .text_color(rgb(palette.ink))
        .tooltip(hint("Machines", palette))
        .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.toggle_menu(Menu::Machines, cx)))
        .child(icon(Icon::Cpu, glyph::TOP_BAR_NEW_PANE, palette.ink))
        .child(div().min_w_0().truncate().child(SharedString::from(name)))
        .children(away.then(|| status_dot(palette)));
    Some(
        row()
            .debug_selector(|| "machines".to_owned())
            .relative()
            .min_w(px(layout::TOP_BAR_CONTROL_HEIGHT))
            .child(button)
            .children(open.then(|| {
                menus::popup_up_to(
                    palette,
                    Anchor::TopLeft,
                    (0.0, layout::TOP_BAR_CONTROL_HEIGHT + desktop::POPUP_GAP),
                    desktop::SWITCH_POPOVER_MAXIMUM_HEIGHT,
                    menus::list(rows),
                    cx,
                )
            }))
            .into_any_element(),
    )
}

/// Each machine as a heading, then its workspaces to open, or why it has none to offer.
fn machine_rows(
    window: &Workbench,
    cx: &mut Context<Workbench>,
    palette: &Palette,
) -> Vec<AnyElement> {
    let mut rows = Vec::new();
    for row in window.machines.rows(Some(&window.state)) {
        let heading =
            menus::heading(palette, &title_of(&row)).id(id("machine-heading", row.id.as_str()));
        if row.in_view {
            rows.push(heading.into_any_element());
        } else {
            // A machine with no workspace can be brought into view too, to read what it says.
            let machine = row.id.clone();
            let show = move |this: &mut Workbench, cx: &mut Context<Workbench>| {
                machines::switch(this, &machine, cx)
            };
            rows.push(menus::on_pick(heading.cursor_pointer(), cx, show));
        }
        for (workspace_id, name) in workspaces_of(window, &row) {
            let machine = row.id.clone();
            let chosen = row.in_view
                && window.state.selected_workspace_id().as_deref() == Some(&workspace_id);
            let kind = workspace_kind(&workspace_id);
            let open = move |this: &mut Workbench, cx: &mut Context<Workbench>| {
                machines::open_workspace(this, &machine, &workspace_id, cx)
            };
            rows.push(pick(palette, &kind, &row, name, Some(chosen), cx, open));
        }
        rows.extend(machine_notes(&row, window, cx));
    }
    rows.push(add_row(cx, palette));
    rows
}

/// The row that opens the sheet that adds a machine, in the machine list and in the "+" menu.
pub(super) fn add_row(cx: &mut Context<Workbench>, palette: &Palette) -> AnyElement {
    let item = menus::item(palette, "add-machine", "Add a machine\u{2026}");
    menus::on_pick(item, cx, machines::form::open)
}

/// What a machine's heading says: its name, the name it gave itself when that differs, whether it
/// is in view and how many requests wait on it.
fn title_of(row: &Row<'_>) -> String {
    let mut title = row.name.clone();
    if let Some(named) = row.presence.named().filter(|named| named.name != row.name) {
        title.push_str(&format!(" ({})", named.name));
    }
    if row.in_view {
        title.push_str(" \u{b7} in view");
    }
    if row.waiting > 0 {
        title.push_str(&format!(" \u{b7} {} waiting", row.waiting));
    }
    title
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
fn machine_notes(row: &Row<'_>, wb: &Workbench, cx: &mut Context<Workbench>) -> Vec<AnyElement> {
    let palette = wb.theme.palette();
    let mut notes = Vec::new();
    if let Some(words) = state_words(row.presence) {
        notes.push(menus::note(palette, words).into_any_element());
        if let Some(kind) = row.presence.kind() {
            notes.push(menus::note(palette, kind).into_any_element());
        }
    }
    if let Some(command) = row.presence.command(row.target.as_ref()) {
        notes.push(command_line(palette, &command).into_any_element());
    }
    if row.presence.offers_try_again() {
        let machine = row.id.clone();
        let again = move |this: &mut Workbench, cx: &mut Context<Workbench>| {
            machines::try_again(this, &machine, cx)
        };
        notes.push(pick(palette, "again", row, TRY_AGAIN, None, cx, again));
    }
    if let Some(linger) = row.linger() {
        notes.push(menus::note(palette, MACHINE_LINGER_WARNING).into_any_element());
        notes.push(command_line(palette, &linger.command).into_any_element());
        let machine = row.id.clone();
        let check = move |this: &mut Workbench, cx: &mut Context<Workbench>| {
            machines::check_again(this, &machine, cx)
        };
        notes.push(pick(palette, "linger", row, "Check again", None, cx, check));
    }
    if !row.local {
        if wb.machines.is_removing(&row.id) {
            notes.push(
                menus::note(palette, "Removing\u{2026}")
                    .debug_selector(|| format!("machine-remove-{}", row.id.as_str()))
                    .into_any_element(),
            );
        } else {
            let machine = row.id.clone();
            let rule = machines::form::removal(wb, &row.id);
            let pressed = wb
                .menus
                .is_armed(&machines::form::removal_key(&row.id, rule));
            let text = if pressed && rule != RemovalRule::Refuse {
                "Press again to remove"
            } else {
                "Remove this machine"
            };
            let frame = menus::item(palette, &id("machine-remove", row.id.as_str()), text)
                .debug_selector(|| format!("machine-remove-{}", row.id.as_str()));
            notes.push(menus::on_click(frame, cx, move |this, click, cx| {
                machines::form::remove(this, &machine, click.click_count(), cx)
            }));
            if let Some(words) = rule.note().filter(|_| pressed) {
                notes.push(menus::note(palette, words).into_any_element());
            }
            if pressed && rule != RemovalRule::Refuse {
                let warnings = [
                    wb.machines.removal_warning(&row.id).map(str::to_owned),
                    unsent::removal_note(wb, &row.id),
                ];
                for words in warnings.into_iter().flatten() {
                    notes.push(menus::note(palette, words).into_any_element());
                }
            }
        }
    }
    if row.presence.changed_to().is_some() {
        let machine = row.id.clone();
        let frame = menus::item(
            palette,
            &pick_key("confirm", &row.id),
            MACHINE_ENGINE_CHANGED_CONFIRM,
        );
        notes.push(menus::on_click(frame, cx, move |this, click, cx| {
            confirm_click(this, &machine, click.click_count(), cx);
        }));
        let loses = change_loss(wb, &row.id);
        notes.extend(loses.map(|words| menus::note(palette, words).into_any_element()));
    }
    notes
}

/// Why the machine in view is not connected, when it has stopped dialling on its own and waits
/// for the person.
pub(super) fn waiting_words(window: &Workbench) -> Option<&'static str> {
    window
        .machines
        .presence()
        .filter(|presence| presence.waits_for_person())
        .and_then(Presence::words)
}

/// What a machine that is not connected says of itself: why, or that it is being dialled.
fn state_words(presence: &Presence) -> Option<&'static str> {
    let dialling = (!presence.is_connected()).then_some(ENGINE_CONNECTING);
    presence.words().or(dialling)
}

/// Where the panes of a machine that is not connected would be: whose place it is, why nothing is
/// here, what the person can do about it, and the way back to this computer. Nothing here is about
/// this computer's own engine (`EngineInView`).
pub(super) fn away_stage(
    window: &Workbench,
    palette: &'static Palette,
    cx: &mut Context<Workbench>,
) -> AnyElement {
    let machine = window.machines.in_view().clone();
    let presence = window.machines.presence();
    let button = |kind: &str, role, text: &'static str| {
        role_button(
            palette,
            id(&format!("machine-away-{kind}"), machine.as_str()),
            role,
        )
        .child(text)
    };
    let mut buttons = row().flex_wrap().justify_center().gap(px(space::X8));
    if presence.is_some_and(|presence| presence.changed_to().is_some()) {
        let id = machine.clone();
        buttons = buttons.child(
            button("confirm", Role::Primary, MACHINE_ENGINE_CHANGED_CONFIRM).on_click(cx.listener(
                move |this, click: &ClickEvent, _, cx| {
                    confirm_click(this, &id, click.click_count(), cx)
                },
            )),
        );
    }
    // Offered while a timer dials too: the person need not wait for it.
    if presence.is_some_and(Presence::can_try_again) {
        let id = machine.clone();
        buttons = buttons.child(
            button("again", Role::Secondary, TRY_AGAIN)
                .on_click(cx.listener(move |this, _, _, cx| machines::try_again(this, &id, cx))),
        );
    }
    let back = button("back", Role::Secondary, "Show this computer")
        .debug_selector(|| "machine-away-back".to_owned())
        .on_click(cx.listener(|this, _, _, cx| machines::switch(this, &MachineId::local(), cx)));
    empty_state(palette, None, window.machines.in_view_name(), None)
        .child(away_lines(window, palette).items_center().text_center())
        .child(caption(palette).child(MACHINE_AWAY))
        .child(buttons.child(back))
        .children(change_loss(window, &machine).map(|words| caption(palette).child(words)))
        .into_any_element()
}

/// The second click of a double click does not confirm a changed engine after the first asked.
fn confirm_click(wb: &mut Workbench, id: &MachineId, clicks: usize, cx: &mut Context<Workbench>) {
    let armed = wb.menus.is_armed(&unsent::change_key(id));
    if !armed || soyeht_client::switch::may_end(clicks) {
        machines::confirm(wb, id, cx);
    }
}

/// What going on with a changed engine loses, under its button once it was pressed.
fn change_loss(window: &Workbench, machine: &MachineId) -> Option<String> {
    let pressed = window.menus.is_armed(&unsent::change_key(machine));
    pressed
        .then(|| unsent::change_note(window, machine))
        .flatten()
}

/// The state of the machine in view, which is not connected, with the command the person runs.
pub(super) fn away_lines(window: &Workbench, palette: &Palette) -> Div {
    let rows = window.machines.rows(None);
    let row = rows.iter().find(|row| row.in_view);
    let presence = row.map(|row| row.presence);
    let words = presence.and_then(state_words);
    let kind = presence.and_then(Presence::kind).map(str::to_owned);
    let command = row.and_then(|row| row.presence.command(row.target.as_ref()));
    column()
        .debug_selector(|| "machine-away".to_owned())
        .max_w(px(layout::READINESS_WIDTH))
        .gap(px(space::X8))
        .children(words.map(|words| caption(palette).child(words)))
        .children(kind.map(|kind| caption(palette).child(kind)))
        .children(command.map(|command| command_line(palette, &command)))
}

fn pick_key(kind: &str, machine: &MachineId) -> SharedString {
    id(&format!("machine-{kind}"), machine.as_str())
}

fn workspace_kind(workspace_id: &str) -> String {
    format!("workspace-{workspace_id}")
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
    let key = pick_key(kind, &row.id);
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

#[cfg(test)]
mod tests {
    use crate::{
        destination::Destination,
        open_menu::Menu,
        prefs::Section,
        workbench::{
            Workbench,
            machines::{switch, testing},
        },
    };
    use gpui::{Entity, TestAppContext};
    use soyeht_client::{
        Event, Snapshot,
        machines::{MachineId, Reason, RouteEnd},
    };

    /// The machine in view loses its connection, or never had one, after `last` was its state.
    fn lost(cx: &mut TestAppContext, remote: bool, last: Snapshot) -> Entity<Workbench> {
        let workbench = testing::window(cx, remote);
        let end = RouteEnd {
            reason: Reason::Unreachable,
            kind: None,
        };
        let mut events = vec![Event::Connected(last)];
        if remote {
            events.push(Event::RouteEnded(end));
        }
        events.push(Event::Disconnected("lost".into()));
        workbench.update(cx, |this, cx| testing::tell(this, events, cx));
        workbench
    }

    fn drawn(cx: &mut TestAppContext, workbench: &Entity<Workbench>) -> [bool; 2] {
        ["machine-away", "this-computer-down"].map(|name| testing::draws(cx, workbench, name))
    }

    #[gpui::test]
    fn a_machine_out_of_reach_speaks_of_itself_and_this_computer_of_its_own_engine(
        cx: &mut TestAppContext,
    ) {
        for remote in [true, false] {
            let workbench = lost(cx, remote, Snapshot::default());
            assert_eq!(drawn(cx, &workbench), [remote, !remote]);
            assert_eq!(testing::draws(cx, &workbench, "machine-away-back"), remote);
        }
    }

    #[gpui::test]
    fn a_place_with_no_pane_to_draw_follows_the_rule_and_a_pane_that_is_drawn_stays(
        cx: &mut TestAppContext,
    ) {
        for remote in [true, false] {
            // The workspace it last told of holds one terminal.
            let workbench = lost(cx, remote, testing::snapshot("terminal"));
            assert_eq!(drawn(cx, &workbench), [false, false]);
            for place in [Destination::Editor, Destination::Web] {
                workbench.update(cx, |this, _| this.destination = place);
                assert_eq!(drawn(cx, &workbench), [remote, !remote], "{place:?}");
            }
        }
    }

    #[gpui::test]
    fn the_way_back_from_a_machine_out_of_reach_leaves_nothing_of_it(cx: &mut TestAppContext) {
        let workbench = lost(cx, true, Snapshot::default());
        workbench.update(cx, |this, cx| switch(this, &MachineId::local(), cx));
        assert_eq!(drawn(cx, &workbench), [false, true]);
    }

    #[gpui::test]
    fn the_setup_page_of_a_machine_out_of_reach_shows_its_state(cx: &mut TestAppContext) {
        for remote in [true, false] {
            let workbench = lost(cx, remote, testing::snapshot("terminal"));
            workbench.update(cx, |this, cx| {
                this.toggle_menu(Menu::Settings, cx);
                this.select_section(Section::Setup, cx);
            });
            assert_eq!(testing::draws(cx, &workbench, "machine-away"), remote);
        }
    }

    #[test]
    fn every_workspace_of_a_machine_has_its_own_row_key() {
        let local = MachineId::local();
        let first = super::pick_key(&super::workspace_kind("w1"), &local);
        let second = super::pick_key(&super::workspace_kind("w2"), &local);
        assert_ne!(first, second);
    }

    #[gpui::test]
    fn a_machine_that_waits_for_the_person_gives_its_words_instead_of_reconnecting(
        cx: &mut TestAppContext,
    ) {
        let workbench = testing::window(cx, true);
        let end = |reason| {
            vec![
                Event::RouteEnded(RouteEnd { reason, kind: None }),
                Event::Disconnected("ended".into()),
            ]
        };
        workbench.update(cx, |this, cx| {
            testing::tell(this, end(Reason::Unreachable), cx);
            assert_eq!(super::waiting_words(this), None);
            testing::tell(this, end(Reason::NeedsLogin), cx);
            assert_eq!(super::waiting_words(this), Some(Reason::NeedsLogin.text()));
        });
    }
}
