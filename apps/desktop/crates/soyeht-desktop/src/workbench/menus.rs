//! The open menu, the rail and the place on show.

use super::Workbench;
use crate::{destination::Destination, open_menu::Menu};
use gpui::Context;
use soyeht_client::new_terminal;
use std::time::Instant;

impl Workbench {
    pub(crate) fn toggle_menu(&mut self, menu: Menu, cx: &mut Context<Self>) {
        if matches!(menu, Menu::NewPane) {
            // The new pane lands among the others, which are shown again (ADR 0184).
            self.stage.zoom.leave();
        }
        if self.menus.toggle(menu.clone(), Instant::now()) {
            // The popup of another control is measured again.
            crate::views::menus::control_forgotten(cx);
            self.forget_cloud_forms_when_prefs_closed();
            if self.menus.is_open(&menu) {
                match &menu {
                    Menu::Harness(pane_id) => self.begin_switch(pane_id, cx),
                    Menu::Settings => self.begin_prefs(cx),
                    Menu::Inbox => crate::inbox_flow::begin(self, cx),
                    _ => {}
                }
            }
            cx.notify();
        }
    }

    pub(crate) fn close_menu(&mut self, cx: &mut Context<Self>) {
        if self.menus.close() {
            self.forget_cloud_forms_when_prefs_closed();
            cx.notify();
        }
    }

    /// Preferences are not open: what the cloud provider forms hold (a typed key and its undo history,
    /// a button armed for a second press) goes with them.
    fn forget_cloud_forms_when_prefs_closed(&mut self) {
        if !self.prefs_open() {
            self.prefs.cloud = crate::cloud_form::CloudUi::default();
        }
    }

    /// A click outside the open menu closed it.
    pub(crate) fn dismiss_menu(&mut self, cx: &mut Context<Self>) {
        // A list inside Preferences closes before the panel does.
        if self.prefs.mode_menu.take().is_some() {
            cx.notify();
            return;
        }
        if self.menus.dismiss(Instant::now()) {
            self.forget_cloud_forms_when_prefs_closed();
            cx.notify();
        }
    }

    /// Lists or folds the harnesses a new terminal can run, in the "+" menu.
    pub(crate) fn toggle_terminal_harnesses(&mut self, cx: &mut Context<Self>) {
        let listed = new_terminal::offered(self.state.harnesses())
            .into_iter()
            .map(|harness| harness.id.clone())
            .collect();
        self.menus.toggle_terminal_harnesses(listed);
        cx.notify();
    }

    /// Opens or closes the "More agents" entry of the open harness picker.
    pub(crate) fn toggle_more_harnesses(&mut self, cx: &mut Context<Self>) {
        self.menus.toggle_more_harnesses();
        cx.notify();
    }

    pub(crate) fn toggle_rail(&mut self, cx: &mut Context<Self>) {
        self.rail_open = !self.rail_open;
        cx.notify();
    }

    pub(crate) fn select_destination(&mut self, destination: Destination, cx: &mut Context<Self>) {
        self.hide_start();
        self.destination = destination;
        if destination == Destination::Tasks {
            self.refresh_tasks();
        }
        cx.notify();
    }
}
