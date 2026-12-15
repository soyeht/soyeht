//! The needs-you inbox as the window runs it (contract 24): the search field, the filter and the
//! row the keys have chosen. The rows, their order, the filters and the choice are
//! `soyeht_client::needs_you`'s; this holds what the open picker has chosen and jumps to a pane.

use crate::composer_field::{ComposerEvent, ComposerField, new_field};
use crate::{open_menu::Menu, workbench::Workbench};
use gpui::{App, Context, Entity, Window};
use soyeht_client::{
    State,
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
}

/// What the picker shows: the rows for its filter and query, and the pane of the chosen one.
pub struct Listing {
    pub rows: Vec<Row>,
    pub chosen: Option<String>,
    pub search: Entity<ComposerField>,
    pub filter: Filter,
}

impl Inbox {
    fn new(search: Entity<ComposerField>) -> Self {
        Self {
            search,
            filter: Filter::All,
            chosen: None,
            typed: String::new(),
            open_requested: false,
        }
    }

    /// The rows for the filter and what is typed; a change of the query clears the choice.
    pub fn listing(&mut self, state: &State, cx: &App) -> Listing {
        let query = self.search.read(cx).draft().text().to_owned();
        if self.typed != query {
            self.typed.clone_from(&query);
            self.chosen = None;
        }
        let rows = needs_you::shown(&state.needs_you_rows(), self.filter, &query);
        self.chosen = step(&rows, self.chosen.as_deref(), 0);
        Listing {
            chosen: self.chosen.clone(),
            filter: self.filter,
            search: self.search.clone(),
            rows,
        }
    }

    /// Up and Down move the choice.
    fn step_choice(&mut self, state: &State, by: isize, cx: &App) {
        let listing = self.listing(state, cx);
        self.chosen = step(&listing.rows, listing.chosen.as_deref(), by);
    }

    pub fn set_filter(&mut self, filter: Filter) {
        self.filter = filter;
        self.chosen = None;
    }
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

/// Opens the chosen row when Return or Tab asked for it: the window is at hand at the start of
/// a frame, which a key handler of the field does not hold.
pub(crate) fn settle(workbench: &mut Workbench, window: &mut Window, cx: &mut Context<Workbench>) {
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

/// Goes to the pane of a row, in its workspace, and closes the picker.
pub(crate) fn open_row(
    workbench: &mut Workbench,
    pane_id: &str,
    window: &mut Window,
    cx: &mut Context<Workbench>,
) {
    workbench.focus_pane(pane_id, window, cx);
    workbench.inbox = None;
}

/// The shortcut: opens the picker, or closes it when it is open.
pub(crate) fn toggle(workbench: &mut Workbench, cx: &mut Context<Workbench>) {
    if workbench.sheet_is_modal() {
        return;
    }
    workbench.toggle_menu(Menu::Inbox, cx);
}
