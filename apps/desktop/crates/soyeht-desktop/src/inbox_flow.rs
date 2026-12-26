//! The needs-you inbox as the window runs it (contract 24): the search field, the filter and the
//! row the keys have chosen. The rows, their order, the filters and the choice are
//! `soyeht_client::needs_you`'s; this holds what the open picker has chosen and jumps to a pane.

use crate::composer_field::{ComposerEvent, ComposerField, new_field};
use crate::destination::Destination;
use crate::{open_menu::Menu, workbench::Workbench};
use gpui::{App, Context, Entity, Focusable, ScrollHandle, Window};
use soyeht_client::{
    Connection, State,
    needs_you::{self, Filter, Row},
    text_input::keys::Completion,
};

/// What the open picker holds: its search field, its filter and the row Return would open.
pub struct Inbox {
    search: Entity<ComposerField>,
    filter: Filter,
    /// The pane of the chosen row; cleared when the query or the filter changes, which chooses
    /// the first row (`needs_you::choice`).
    chosen: Option<String>,
    /// What the search held when the choice was last settled, to tell a change of the query.
    typed: String,
    /// Return or Tab asked to open the chosen row; the next frame has the window to do it with.
    open_requested: bool,
    /// The list's scroll, which follows the choice.
    scroll: ScrollHandle,
}

/// What the picker shows: the rows for its filter and query, and the pane of the chosen one.
pub struct Listing {
    pub rows: Vec<Row>,
    pub chosen: Option<String>,
    pub search: Entity<ComposerField>,
    pub filter: Filter,
    pub scroll: ScrollHandle,
}

impl Inbox {
    fn new(search: Entity<ComposerField>) -> Self {
        Self {
            search,
            filter: Filter::All,
            chosen: None,
            typed: String::new(),
            open_requested: false,
            scroll: ScrollHandle::new(),
        }
    }

    /// The rows for the filter and what is typed; a change of the query clears the choice.
    pub fn listing(&mut self, state: &State, cx: &App) -> Listing {
        let query = self.search.read(cx).draft().text().to_owned();
        if self.typed != query {
            self.typed.clone_from(&query);
            self.chosen = None;
            self.scroll.scroll_to_item(0);
        }
        let rows = needs_you::shown(&state.needs_you_rows(), self.filter, &query);
        self.chosen = step(&rows, self.chosen.as_deref(), 0);
        Listing {
            chosen: self.chosen.clone(),
            filter: self.filter,
            search: self.search.clone(),
            scroll: self.scroll.clone(),
            rows,
        }
    }

    /// Up and Down move the choice.
    fn step_choice(&mut self, state: &State, by: isize, cx: &App) {
        let listing = self.listing(state, cx);
        self.chosen = step(&listing.rows, listing.chosen.as_deref(), by);
        if let Some(at) = place_of(&listing.rows, self.chosen.as_deref()) {
            self.scroll.scroll_to_item(at);
        }
    }

    pub fn set_filter(&mut self, filter: Filter) {
        self.filter = filter;
        self.chosen = None;
        self.scroll.scroll_to_item(0);
    }
}

/// The place of the chosen row in the list.
fn place_of(rows: &[Row], chosen: Option<&str>) -> Option<usize> {
    rows.iter()
        .position(|row| Some(row.pane_id.as_str()) == chosen)
}

fn step(rows: &[Row], current: Option<&str>, by: isize) -> Option<String> {
    let ids: Vec<&str> = rows.iter().map(|row| row.pane_id.as_str()).collect();
    needs_you::choice(&ids, current, by).map(str::to_owned)
}

/// The picker has just opened: an empty search, every pane, the first row chosen.
pub(crate) fn begin(window: &mut Workbench, cx: &mut Context<Workbench>) {
    let search = new_field(window.theme.palette(), cx);
    cx.subscribe(&search, |this, _, event: &ComposerEvent, cx| match event {
        ComposerEvent::Dismiss => this.close_menu(cx),
        ComposerEvent::Submit => request_open(this, cx),
        ComposerEvent::Attach => {}
    })
    .detach();
    cx.subscribe(&search, |this, _, key: &Completion, cx| match *key {
        Completion::Step(by) => {
            if let Some(inbox) = this.inbox.as_mut() {
                inbox.step_choice(&this.state, by, cx);
            }
            cx.notify();
        }
        Completion::Accept => request_open(this, cx),
    })
    .detach();
    window.focus_field_when_drawn(&search, cx);
    window.inbox = Some(Inbox::new(search));
}

fn request_open(workbench: &mut Workbench, cx: &mut Context<Workbench>) {
    if let Some(inbox) = workbench.inbox.as_mut() {
        inbox.open_requested = true;
    }
    cx.notify();
}

/// Whether the picker is still held after its menu closed: it goes with the menu, whichever way
/// the menu closed (Escape, a click elsewhere, the shortcut, the button, a chosen row).
fn is_left_over(held: bool, menu_open: bool) -> bool {
    held && !menu_open
}

/// Whether the shortcut or the menu entry may open the picker: not while the engine is out of
/// reach, as the button; closing an open one is always possible.
fn may_toggle(open: bool, connected: bool) -> bool {
    open || connected
}

/// At the start of a frame: drops a picker whose menu has closed and gives the keyboard back to
/// the pane in front, then opens the chosen row when Return or Tab asked for it (the window is at
/// hand here, which a key handler of the field does not hold).
pub(crate) fn settle(workbench: &mut Workbench, window: &mut Window, cx: &mut Context<Workbench>) {
    if is_left_over(
        workbench.inbox.is_some(),
        workbench.menus.is_open(&Menu::Inbox),
    ) {
        let search = workbench
            .inbox
            .take()
            .map(|inbox| inbox.search.focus_handle(cx));
        let held = window.focused(cx);
        // A menu or a field that the person went to keeps the keyboard.
        if !workbench.menus.any_open()
            && workbench.field_request.is_none()
            && (held.is_none() || held == search || held.as_ref() == Some(&workbench.focus))
        {
            workbench.focus_pane_or_window(cx);
        }
    }
    let Some(inbox) = workbench.inbox.as_mut() else {
        return;
    };
    if !std::mem::take(&mut inbox.open_requested) {
        return;
    }
    if let Some(pane_id) = inbox.listing(&workbench.state, cx).chosen {
        open_row(workbench, &pane_id, window, cx);
    }
}

/// Goes to the pane of a row: the agents' place and the row's workspace, with the pane focused.
pub(crate) fn open_row(
    workbench: &mut Workbench,
    pane_id: &str,
    window: &mut Window,
    cx: &mut Context<Workbench>,
) {
    workbench.select_destination(Destination::Agents, cx);
    workbench.focus_pane(pane_id, window, cx);
}

/// The shortcut: opens the picker, or closes it when it is open.
pub(crate) fn toggle(workbench: &mut Workbench, cx: &mut Context<Workbench>) {
    let connected = workbench.state.connection == Connection::Connected;
    if workbench.sheet_is_modal() || !may_toggle(workbench.menus.is_open(&Menu::Inbox), connected) {
        return;
    }
    workbench.toggle_menu(Menu::Inbox, cx);
}

#[cfg(test)]
mod seen_tests;
#[cfg(test)]
mod tests {
    use super::*;

    fn row(id: &str) -> Row {
        Row {
            pane_id: id.to_owned(),
            workspace_id: "w".to_owned(),
            workspace_name: "w".to_owned(),
            pane_name: id.to_owned(),
            state: needs_you::State::Done,
            summary: String::new(),
        }
    }

    #[test]
    fn a_picker_whose_menu_closed_is_dropped_and_one_that_never_opened_is_not() {
        assert!(is_left_over(true, false));
        assert!(!is_left_over(true, true));
        assert!(!is_left_over(false, false));
    }

    #[test]
    fn the_shortcut_opens_only_while_connected_and_always_closes() {
        assert!(!may_toggle(false, false));
        assert!(may_toggle(false, true));
        assert!(may_toggle(true, false));
    }

    #[test]
    fn the_list_scrolls_to_the_place_of_the_chosen_row() {
        let rows = [row("a"), row("b"), row("c")];
        assert_eq!(place_of(&rows, Some("c")), Some(2));
        assert_eq!(place_of(&rows, Some("x")), None);
        assert_eq!(place_of(&rows, None), None);
    }
}
