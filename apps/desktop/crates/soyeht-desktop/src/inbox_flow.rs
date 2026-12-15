//! The needs-you inbox as the window runs it (contract 24): the search field, the filter and the
//! row the keys have chosen. The rows, their order and the filters are
//! `soyeht_client::needs_you`'s; this holds what the open picker has chosen and jumps to a pane.

use crate::composer_field::{ComposerEvent, ComposerField, new_field};
use crate::workbench::Workbench;
use gpui::{Context, Entity, Window};
use soyeht_client::{
    needs_you::{self, Filter, Row},
    text_input::keys::Completion,
};

/// What the open picker holds: its search field, its filter and the row Return would open.
pub struct InboxDraft {
    pub search: Entity<ComposerField>,
    pub filter: Filter,
    /// The pane of the chosen row; cleared when the query or the filter changes, which chooses
    /// the first row (`needs_you::choice`).
    chosen: Option<String>,
    /// What the search held when the choice was last settled, to tell a change of the query.
    typed: String,
    /// Return or Tab asked to open the chosen row; the next frame has the window to do it with.
    open_requested: bool,
}

impl Workbench {
    /// The picker has just opened: an empty search, every pane, the first row chosen.
    pub(crate) fn begin_inbox(&mut self, cx: &mut Context<Self>) {
        let search = new_field(self.theme.palette(), cx);
        cx.subscribe(&search, |this, _, event: &ComposerEvent, cx| match event {
            ComposerEvent::Dismiss => this.close_menu(cx),
            ComposerEvent::Submit => this.request_inbox_open(cx),
            ComposerEvent::Attach => {}
        })
        .detach();
        cx.subscribe(&search, |this, _, key: &Completion, cx| {
            this.complete_inbox(*key, cx)
        })
        .detach();
        self.focus_field_when_drawn(&search, cx);
        self.inbox = Some(InboxDraft {
            search,
            filter: Filter::All,
            chosen: None,
            typed: String::new(),
            open_requested: false,
        });
    }

    /// The rows the open picker shows, for its filter and what is typed, and the pane of the
    /// chosen one.
    pub(crate) fn inbox_rows(&mut self, cx: &mut Context<Self>) -> (Vec<Row>, Option<String>) {
        let Some(draft) = self.inbox.as_mut() else {
            return (Vec::new(), None);
        };
        let query = draft.search.read(cx).draft().text().to_owned();
        if draft.typed != query {
            draft.typed.clone_from(&query);
            draft.chosen = None;
        }
        let rows = needs_you::shown(&self.state.needs_you_rows(), draft.filter, &query);
        let chosen = Self::step_choice(&rows, draft.chosen.as_deref(), 0);
        draft.chosen.clone_from(&chosen);
        (rows, chosen)
    }

    fn step_choice(rows: &[Row], current: Option<&str>, step: isize) -> Option<String> {
        let ids: Vec<&str> = rows.iter().map(|row| row.pane_id.as_str()).collect();
        needs_you::choice(&ids, current, step).map(str::to_owned)
    }

    /// Up and Down move the choice, Return and Tab open it.
    fn complete_inbox(&mut self, key: Completion, cx: &mut Context<Self>) {
        match key {
            Completion::Step(by) => {
                let (rows, chosen) = self.inbox_rows(cx);
                if let Some(draft) = self.inbox.as_mut() {
                    draft.chosen = Self::step_choice(&rows, chosen.as_deref(), by);
                }
            }
            Completion::Accept => {
                self.request_inbox_open(cx);
                return;
            }
        }
        cx.notify();
    }

    fn request_inbox_open(&mut self, cx: &mut Context<Self>) {
        if let Some(draft) = self.inbox.as_mut() {
            draft.open_requested = true;
        }
        cx.notify();
    }

    pub(crate) fn choose_inbox_filter(&mut self, filter: Filter, cx: &mut Context<Self>) {
        if let Some(draft) = self.inbox.as_mut() {
            draft.filter = filter;
            draft.chosen = None;
        }
        cx.notify();
    }

    /// Opens the chosen row when Return or Tab asked for it: the window is at hand at the start
    /// of the next frame, which a key handler of the field does not hold.
    pub(crate) fn open_inbox_choice(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let requested = self
            .inbox
            .as_mut()
            .is_some_and(|draft| std::mem::take(&mut draft.open_requested));
        if !requested {
            return;
        }
        if let (_, Some(pane_id)) = self.inbox_rows(cx) {
            self.open_inbox_row(&pane_id, window, cx);
        }
    }

    /// Goes to the pane of a row, in its workspace, and closes the picker.
    pub(crate) fn open_inbox_row(
        &mut self,
        pane_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.focus_pane(pane_id, window, cx);
        self.inbox = None;
    }

    /// The shortcut: opens the picker, or closes it when it is open.
    pub(crate) fn toggle_inbox(
        &mut self,
        _: &crate::workbench::ToggleInbox,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.sheet_is_modal() {
            return;
        }
        self.toggle_menu(crate::open_menu::Menu::Inbox, cx);
    }
}
