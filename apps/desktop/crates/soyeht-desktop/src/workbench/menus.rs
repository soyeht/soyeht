//! The open menu, the rail and the place on show.

use super::Workbench;
use crate::{destination::Destination, open_menu::Menu};
use gpui::{Context, FocusHandle};
use soyeht_client::{Command, Connection, new_terminal};
use std::time::Instant;

impl Workbench {
    pub(crate) fn toggle_menu(&mut self, menu: Menu, cx: &mut Context<Self>) {
        let closed = self.menus.current().cloned();
        if self.menus.toggle(menu.clone(), Instant::now()) {
            self.finish_menu_change(closed, &menu, cx);
        }
    }

    pub(super) fn open_menu(&mut self, menu: Menu, cx: &mut Context<Self>) {
        let closed = self.menus.current().cloned();
        self.menus.open(menu.clone());
        self.finish_menu_change(closed, &menu, cx);
    }

    fn finish_menu_change(&mut self, closed: Option<Menu>, menu: &Menu, cx: &mut Context<Self>) {
        // The popup of another control is measured again.
        crate::views::menus::control_forgotten(cx);
        self.on_menu_changed(closed, true, cx);
        if self.menus.is_open(menu) {
            self.cancel_rename(cx);
            match menu {
                Menu::Harness(pane_id) => self.begin_switch(pane_id, cx),
                Menu::Race(pane_id) => self.begin_race(pane_id, cx),
                Menu::Settings => self.begin_prefs(cx),
                Menu::Inbox => crate::inbox_flow::begin(self, cx),
                Menu::StartAgent if self.state.connection == Connection::Connected => {
                    self.send(Command::LoadHarnesses { rescan: true });
                }
                _ => {}
            }
            if takes_window_focus(menu) && !matches!(menu, Menu::Settings) {
                self.field_request = Some(self.focus.clone());
            }
            self.menu_focus = self.field_request.clone();
        }
        cx.notify();
    }

    pub(crate) fn close_menu(&mut self, cx: &mut Context<Self>) {
        let closed = self.menus.current().cloned();
        if self.menus.close() {
            self.on_menu_changed(closed, true, cx);
            cx.notify();
        }
    }

    /// Escape: closes a list or form inside Preferences first, else the open menu. Returns
    /// whether anything closed, so the key is not passed on.
    pub(crate) fn escape_menu(&mut self, cx: &mut Context<Self>) -> bool {
        if self.prefs_open() {
            if self.prefs.mode_menu.take().is_some() {
                self.restore_mode_menu_focus(cx);
                cx.notify();
                return true;
            }
            if self.prefs.section() == crate::prefs::Section::Skills
                && self.prefs.skill_form_shown()
            {
                self.escape_skill(cx);
                return true;
            }
            if self.prefs.section() == crate::prefs::Section::Voice
                && (self.prefs.cloud.form.is_some() || self.prefs.cloud.key.is_some())
            {
                crate::cloud_form::cancel(self, cx);
                return true;
            }
        }
        if !self.menus.any_open() {
            return false;
        }
        self.close_menu(cx);
        true
    }

    /// Closes the menu of a pane that is no longer in the selected workspace: nothing draws it,
    /// and Escape would go to it.
    pub(crate) fn close_menu_of_gone_pane(&mut self, cx: &mut Context<Self>) {
        let selected = self.state.selected_workspace_id();
        let gone = self.menus.pane_id().is_some_and(|pane_id| {
            let pane = self.state.pane(pane_id);
            pane.is_none_or(|pane| Some(&pane.workspace_id) != selected.as_ref())
        });
        if gone {
            self.close_menu(cx);
        }
    }

    /// Drops state that belongs only to a menu once that menu is no longer open: the transient
    /// popups and secret keys of Preferences and the harness switch draft.
    fn on_menu_changed(&mut self, closed: Option<Menu>, restore: bool, cx: &mut Context<Self>) {
        if !self.prefs_open() {
            self.prefs.close();
            crate::cloud_form::forget_keys(self, cx);
            if closed == Some(Menu::Settings) {
                // No control of Preferences takes the keyboard any more.
                self.field_request = None;
            }
        }
        if !self.menus.is_open(&Menu::Inbox) {
            self.inbox = None;
        }
        if self.switch.as_ref().is_some_and(|draft| {
            !self
                .menus
                .is_open(&Menu::Harness(draft.choices.pane_id.clone()))
        }) {
            self.switch = None;
        }
        if let Some(Menu::Loop(pane_id)) = &closed
            && !self.menus.is_open(&Menu::Loop(pane_id.clone()))
            && let Some(ui) = self.panes.get_mut(pane_id)
            && ui
                .loop_form
                .as_ref()
                .is_some_and(|form| form.submitting.is_none())
        {
            ui.loop_form = None;
        }
        let hover = self
            .menus
            .current()
            .filter(|menu| takes_window_focus(menu))
            .map(|_| self.theme.palette().hover);
        crate::views::menus::set_keyboard(hover, cx);
        if restore {
            self.menu_focus = None;
        }
        let chip = self.start_chip_for(closed.as_ref());
        if restore && !self.menus.any_open() {
            if let Some(chip) = chip.filter(|_| self.start_shown() && !self.sheet_is_modal()) {
                self.focus_request = None;
                self.field_request = Some(chip);
            } else {
                self.focus_pane_or_window(cx);
            }
        }
    }

    /// The chip of the start form the keyboard opened `closed` from. A person who used the mouse
    /// goes on typing in the message instead.
    fn start_chip_for(&mut self, closed: Option<&Menu>) -> Option<FocusHandle> {
        let keys = self.start_keys.as_mut()?;
        let chip = match closed? {
            Menu::StartFolder => &keys.folder,
            Menu::StartAgent => &keys.agent,
            _ => return None,
        };
        std::mem::take(&mut keys.menu_by_key).then(|| chip.clone())
    }

    /// A click outside the open menu closed it.
    pub(crate) fn dismiss_menu(&mut self, cx: &mut Context<Self>) {
        let now = Instant::now();
        // A list inside Preferences closes before the panel does.
        if self.prefs_open() && self.prefs.dismiss_mode_menu(now) {
            self.restore_mode_menu_focus(cx);
            cx.notify();
            return;
        }
        let closed = self.menus.current().cloned();
        if self.menus.dismiss(now) {
            self.on_menu_changed(closed, false, cx);
            // What was clicked may take the keyboard; the next frame gives it back if nothing did.
            self.sheet_holds_keys = true;
            cx.notify();
        }
    }

    /// Lists or folds the harnesses a new terminal can run, in the "+" menu.
    pub(crate) fn toggle_terminal_harnesses(&mut self, cx: &mut Context<Self>) {
        let listed = new_terminal::listed(self.state.harnesses());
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
        if self.destination != destination {
            self.destination = destination;
            self.state.person_moved();
        }
        self.focus_pane_or_window(cx);
        if destination == Destination::Tasks {
            self.refresh_tasks();
        }
        cx.notify();
    }
}

/// Menus without a field of their own take the keyboard from any pane behind them while open.
pub(super) fn takes_window_focus(menu: &Menu) -> bool {
    !matches!(menu, Menu::Harness(_) | Menu::Inbox)
}

#[cfg(test)]
mod tests {
    use super::{
        super::machines::testing::{agent_window, draw, tell},
        *,
    };
    use crate::rename::RenameTarget;
    use soyeht_client::{Event, Snapshot};

    #[gpui::test]
    fn every_way_of_closing_a_menu_runs_the_shared_cleanup(cx: &mut gpui::TestAppContext) {
        let open = |this: &mut Workbench, cx: &mut Context<Workbench>| {
            this.toggle_menu(Menu::Harness("t".into()), cx);
            assert!(this.switch.is_some());
        };
        let closed = |this: &Workbench| !this.menus.any_open() && this.switch.is_none();
        let workbench = agent_window(cx);
        let window = draw(cx, &workbench);

        workbench.update_in(window, |this, window, cx| {
            open(this, cx);
            window.focus(&this.focus, cx);
        });
        window.simulate_keystrokes("escape");
        workbench.read_with(window, |this, _| assert!(closed(this), "Escape"));

        workbench.update_in(window, |this, window, cx| {
            open(this, cx);
            this.focus_pane("t", window, cx);
            assert!(closed(this), "a pane chosen");
            open(this, cx);
            this.begin_rename(RenameTarget::Pane("t".into()), "t", window, cx);
            assert!(closed(this), "a rename");
        });
    }

    #[gpui::test]
    fn closing_a_pane_or_emptying_overflow_closes_its_menu(cx: &mut gpui::TestAppContext) {
        let workbench = agent_window(cx);
        workbench.update(cx, |this, cx| {
            this.toggle_menu(Menu::More("t".into()), cx);
            tell(this, Vec::new(), cx);
            assert!(this.menus.any_open());
            tell(this, vec![Event::Connected(Snapshot::default())], cx);
            assert!(!this.menus.any_open());

            this.toggle_menu(Menu::Overflow, cx);
            assert!(this.menus.is_open(&Menu::Overflow));
        });
        let window = draw(cx, &workbench);
        workbench.read_with(window, |this, _| assert!(!this.menus.any_open()));
    }

    #[gpui::test]
    fn each_opening_of_the_agent_list_looks_for_agents_once(cx: &mut gpui::TestAppContext) {
        let rescans = |this: &Workbench| {
            let sent = this.sent.iter();
            sent.filter(|command| matches!(command, Command::LoadHarnesses { rescan: true }))
                .count()
        };
        let workbench = agent_window(cx);
        workbench.update(cx, |this, cx| {
            this.open_start(cx);
            this.sent.clear();
            for (open, looked) in [(true, 1), (false, 1), (true, 2)] {
                this.toggle_menu(Menu::StartAgent, cx);
                assert_eq!(this.menus.is_open(&Menu::StartAgent), open);
                assert_eq!(rescans(this), looked);
            }
        });
        draw(cx, &workbench);
        workbench.read_with(cx, |this, _| assert_eq!(rescans(this), 2, "a redraw"));
    }

    #[gpui::test]
    fn switching_machines_cleans_the_outgoing_machines_menu(cx: &mut gpui::TestAppContext) {
        let workbench = agent_window(cx);
        workbench.update(cx, |this, cx| {
            let pane = this.state.panes()[0].clone();
            let goes_and_comes_back = |this: &mut Workbench, cx: &mut Context<Workbench>| {
                let other = this.machines.rows(None)[1].id.clone();
                super::super::machines::switch(this, &other, cx);
                let local = soyeht_client::machines::MachineId::local();
                super::super::machines::switch(this, &local, cx);
            };

            this.toggle_menu(Menu::Harness(pane.pane_id.clone()), cx);
            assert!(this.switch.is_some() && this.web_covered());
            goes_and_comes_back(this, cx);
            assert!(!this.menus.any_open() && this.switch.is_none() && !this.web_covered());

            this.toggle_menu(Menu::Loop(pane.pane_id.clone()), cx);
            this.ensure_loop_form(&pane, cx);
            assert!(this.loop_form(&pane.pane_id).is_some());
            goes_and_comes_back(this, cx);
            assert!(!this.menus.any_open() && this.loop_form(&pane.pane_id).is_none());
        });
    }

    #[gpui::test]
    fn disconnect_closes_new_pane_and_inbox_menus(cx: &mut gpui::TestAppContext) {
        let workbench = agent_window(cx);
        let window = draw(cx, &workbench);
        for menu in [Menu::NewPane, Menu::Inbox] {
            workbench.update_in(window, |this, _, cx| {
                this.toggle_menu(menu.clone(), cx);
                assert!(this.menus.is_open(&menu));
                tell(this, vec![Event::Disconnected("lost".into())], cx);
            });
            window.run_until_parked();
            workbench.update_in(window, |this, _, cx| {
                assert!(!this.menus.any_open());
                tell(this, vec![Event::Connected(Snapshot::default())], cx);
            });
        }
    }
}
