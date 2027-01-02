//! Web panes: the pages the window shows, kept in step with the panes the engine holds, and what
//! the person asks of them (an address, back, forward, reload, a new pane).

use super::Workbench;
use crate::{
    web_page::{Signal, WebRegistry},
    web_surface::WebSurface,
};
use gpui::{AppContext, Context, Entity, Focusable};
use soyeht_client::{Command, Event, State, web_host::PersonInput};
use soyeht_protocol::{EventName, Pane, PaneMode, WebNavigationAction};
use std::sync::Arc;

/// The web panes `state` knows of.
pub(super) fn web_panes(state: &State) -> impl Iterator<Item = &Pane> {
    let panes = state.panes().iter();
    panes.filter(|pane| pane.mode == PaneMode::Web)
}

impl Workbench {
    /// Gives the window its web view: the pages, and the signals they raise.
    pub(crate) fn attach_web(
        &mut self,
        registry: Arc<WebRegistry>,
        signals: async_channel::Receiver<Signal>,
        cx: &mut Context<Self>,
    ) {
        self.web = Some(registry);
        self._web_signals = Some(cx.spawn(async move |this, cx| {
            while let Ok(signal) = signals.recv().await {
                if this
                    .update(cx, |this, cx| this.web_signal(&signal, cx))
                    .is_err()
                {
                    break;
                }
            }
        }));
    }

    /// Whether something of the window is drawn over the panes: a menu or a popover, a sheet, or a
    /// divider being dragged. A page that is a window of its own would show above it. The sheets are
    /// the ones [`Workbench::sheet_is_modal`] counts, so one is in both rules or in neither.
    pub(crate) fn web_covered(&self) -> bool {
        self.menus.any_open()
            || self.switch.is_some()
            || self.sheet_is_modal()
            || self.stage.gestures.dragging_divider()
    }

    /// Takes the pages of the panes the last frame did not draw off the screen.
    pub(crate) fn hide_unshown_web(&self) {
        if let Some(registry) = &self.web {
            registry.hide_except(&self.web_shown);
        }
    }

    /// Whether the events can add, remove or change a web pane, or say that an agent drives one.
    pub(super) fn may_change_web_panes(events: &[Event]) -> bool {
        events.iter().any(|event| {
            matches!(
                event,
                Event::Connected(_)
                    | Event::Notification {
                        name: EventName::PaneCreated
                            | EventName::PaneClosed
                            | EventName::PaneUpdated
                            | EventName::PaneRenamed
                            | EventName::WebNavigated
                            | EventName::WebAgentDriving,
                        ..
                    }
            )
        })
    }

    /// Makes the page of each web pane that has none and drops the pages of closed panes. It runs
    /// after the events are applied: a pane the batch brought is in the state only by then.
    pub(super) fn sync_web(&mut self) {
        // The pages are this computer's: a machine that is not in view must not take them away, and
        // a remote machine has no web pane here (contract 22, section 7).
        let Some(registry) = self
            .web
            .as_ref()
            .filter(|_| self.machines.in_view_is_local())
        else {
            return;
        };
        registry.sync(self.web_panes());
        self.tell_pages_of_agents();
    }

    /// Each page learns whether an agent has driven its pane, however young the page is.
    fn tell_pages_of_agents(&self) {
        let Some(registry) = &self.web else {
            return;
        };
        for pane in self.web_panes() {
            if self.state.agent_has_driven(&pane.pane_id)
                && let Some(page) = registry.get(&pane.pane_id)
            {
                page.control().note_agent_driving();
            }
        }
    }

    /// The web panes of the machine in view.
    fn web_panes(&self) -> impl Iterator<Item = &Pane> {
        web_panes(&self.state)
    }

    fn web_signal(&mut self, signal: &Signal, cx: &mut Context<Self>) {
        match signal {
            Signal::Created(_) => {
                if self.machines.in_view_is_local() {
                    self.tell_pages_of_agents();
                }
                cx.notify();
            }
            Signal::Frame(pane_id) => {
                self.with_web_surface(pane_id, cx, |_, cx| cx.notify());
            }
            Signal::State(pane_id) => self.web_state(pane_id, cx),
            Signal::OptionMenu(pane_id) => self.web_option_menu_changed(pane_id, cx),
            Signal::Person(pane_id) => {
                if self.machines.in_view_is_local() {
                    self.focus_request = Some(pane_id.clone());
                }
                self.web_state(pane_id, cx);
            }
        }
    }

    /// Tells the surface of a web pane something, when the pane has drawn one.
    fn with_web_surface(
        &self,
        pane_id: &str,
        cx: &mut Context<Self>,
        tell: impl FnOnce(&mut WebSurface, &mut Context<WebSurface>),
    ) {
        if let Some(surface) = self
            .panes
            .get(pane_id)
            .and_then(|ui| ui.web.surface.clone())
        {
            surface.update(cx, tell);
        }
    }

    fn web_option_menu_changed(&mut self, pane_id: &str, cx: &mut Context<Self>) {
        let next = self
            .web
            .as_ref()
            .and_then(|web| web.get(pane_id))
            .and_then(|page| page.view().option_menu());
        self.with_web_surface(pane_id, cx, |surface, cx| {
            surface.sync_option_menu(next.clone(), cx);
        });
        let key = crate::open_menu::Menu::WebOption(pane_id.to_owned());
        if next.is_some() {
            self.menus.open(key);
            crate::views::menus::control_forgotten(cx);
            cx.notify();
        } else if self.menus.is_open(&key) {
            self.close_menu(cx);
        }
    }

    /// Picks an item from a web pane's `<select>` menu and closes it.
    pub(crate) fn choose_web_option(
        &mut self,
        pane_id: &str,
        menu_id: u64,
        index: usize,
        cx: &mut Context<Self>,
    ) {
        self.note_web(pane_id, PersonInput::Press);
        self.with_web_surface(pane_id, cx, |surface, cx| {
            surface.activate_option(menu_id, index, cx);
        });
        if self
            .menus
            .is_open(&crate::open_menu::Menu::WebOption(pane_id.to_owned()))
        {
            self.close_menu(cx);
        }
    }

    /// Whether `field` currently holds keyboard focus in any open window, queried directly
    /// without depending on a paint.
    pub(crate) fn field_is_focused(
        field: &Entity<crate::composer_field::ComposerField>,
        cx: &mut Context<Self>,
    ) -> bool {
        let handle = field.focus_handle(cx);
        cx.windows().into_iter().any(|window| {
            cx.update_window(window, |_, window, _| handle.is_focused(window))
                .unwrap_or(false)
        })
    }

    /// Whether `pane_id` is a web pane of this computer that the current view draws.
    pub(super) fn web_pane_drawn(&self, pane_id: &str) -> bool {
        if !self.machines.in_view_is_local() {
            return false;
        }
        let Some(pane) = self.state.pane(pane_id) else {
            return false;
        };
        self.state.selected_workspace_id().as_deref() == Some(pane.workspace_id.as_str())
            && self.destination.shows(&pane.mode)
    }

    /// The page moved, or finished loading: the address shows it, and the engine is told where the
    /// page is once it has loaded.
    pub(crate) fn web_state(&mut self, pane_id: &str, cx: &mut Context<Self>) {
        let Some(page) = self.web.as_ref().and_then(|web| web.get(pane_id)) else {
            return;
        };
        let state = page.state();
        let url = state.url;
        // The page is this computer's: its pane is in the replica of the machine in view only while
        // that is this computer.
        let local = self.machines.in_view_is_local();
        let field = local
            .then(|| {
                self.panes
                    .get(pane_id)
                    .and_then(|ui| ui.web.address.clone())
            })
            .flatten();
        if let Some(field) = field {
            let focused = Self::field_is_focused(&field, cx);
            if page.should_sync_address(&url, state.loading, focused)
                && let Some(ui) = self.panes.get_mut(pane_id)
                && (ui.web.shown != url || field.read(cx).draft().text() != url)
            {
                field.update(cx, |field, cx| field.replace(&url, cx));
                ui.web.shown = url;
            }
        }
        // Told to the engine of this computer, which asked for the page, whichever machine is in
        // view: another machine's engine knows no such pane.
        if let Some((generation, url, title)) = page.unreported()
            && let Some(engine) = self.machines.local_engine()
        {
            match engine.send(Command::ReportWebPage {
                pane_id: pane_id.to_owned(),
                generation,
                url: url.clone(),
                title: title.clone(),
            }) {
                Ok(()) => page.mark_reported(url, title),
                Err(failure) => {
                    soyeht_platform::log::failure("desktop.web_report_failed", &failure);
                }
            }
        }
        if self.web_pane_drawn(pane_id) {
            cx.notify();
        }
    }

    /// The pages went on while another machine was in view: their addresses are read again.
    pub(crate) fn refresh_web_addresses(&mut self, cx: &mut Context<Self>) {
        if !self.machines.in_view_is_local() {
            return;
        }
        let pages: Vec<String> = self.web_panes().map(|pane| pane.pane_id.clone()).collect();
        for pane_id in pages {
            self.web_state(&pane_id, cx);
        }
    }

    /// The person used the pane's own controls: the pane is theirs, as after input in its page.
    pub(crate) fn note_web(&self, pane_id: &str, input: PersonInput) -> bool {
        #[cfg(test)]
        noted::add(pane_id, input);
        self.web
            .as_ref()
            .and_then(|web| web.get(pane_id))
            .is_some_and(|page| page.control().note(input))
    }

    /// Sends a web pane to `address`. The engine checks it and asks this window's page to go.
    pub(crate) fn web_go(&mut self, pane_id: &str, address: &str, cx: &mut Context<Self>) {
        let address = address.trim();
        if address.is_empty() {
            return;
        }
        self.note_web(pane_id, PersonInput::Address);
        let sent = self.send(Command::NavigateWeb {
            pane_id: pane_id.to_owned(),
            url: Some(address.to_owned()),
            action: None,
        });
        if !sent {
            self.web_navigate_failed(pane_id, address, cx);
        }
        cx.notify();
    }

    /// Puts the address bar back to the page's real address when navigation to `url` failed,
    /// unless the person has typed something else since.
    pub(crate) fn web_navigate_failed(&mut self, pane_id: &str, url: &str, cx: &mut Context<Self>) {
        let page = self.web.as_ref().and_then(|web| web.get(pane_id));
        let field = self
            .panes
            .get(pane_id)
            .and_then(|ui| ui.web.address.clone());
        let unchanged = field.as_ref().is_some_and(|field| {
            field
                .read(cx)
                .draft()
                .text()
                .replace(['\n', '\r'], "")
                .trim()
                == url
        });
        if !unchanged {
            if let Some(page) = page {
                page.clear_pending_address();
            }
            return;
        }
        let real = match page {
            Some(page) => {
                let current = page.state().url;
                page.revert_address(&current);
                current
            }
            None => self
                .state
                .pane(pane_id)
                .and_then(|pane| pane.url.clone())
                .unwrap_or_default(),
        };
        if let Some(field) = field {
            field.update(cx, |field, cx| field.replace(&real, cx));
        }
        if let Some(ui) = self.panes.get_mut(pane_id) {
            ui.web.shown = real;
        }
    }

    /// Back, forward or again.
    pub(crate) fn web_step(
        &mut self,
        pane_id: &str,
        action: WebNavigationAction,
        cx: &mut Context<Self>,
    ) {
        if let Some(page) = self.web.as_ref().and_then(|web| web.get(pane_id)) {
            page.clear_pending_address();
        }
        self.note_web(pane_id, PersonInput::PaneControl);
        self.send(Command::NavigateWeb {
            pane_id: pane_id.to_owned(),
            url: None,
            action: Some(action),
        });
        cx.notify();
    }

    /// Opens a web pane, empty, in the selected workspace.
    pub(crate) fn open_web(&mut self, cx: &mut Context<Self>) {
        let Some(workspace_id) = self
            .state
            .selected_workspace()
            .map(|w| w.workspace_id.clone())
        else {
            return;
        };
        if self.state.web_open_pending(&workspace_id) {
            return;
        }
        let ticket = self.next_ticket();
        self.state.expect_web_open(ticket, &workspace_id);
        let open = Command::OpenWeb {
            workspace_id,
            url: None,
            incognito: false,
            ticket,
        };
        self.send_open(open, ticket, cx);
    }

    /// Whether a page URL represents an empty pane with no site shown.
    pub(crate) fn is_blank_url(url: &str) -> bool {
        url.is_empty() || url == "about:blank"
    }

    /// Where a web pane takes its keys: the address while the page is empty, else the page.
    pub(crate) fn web_focus(
        &mut self,
        pane_id: &str,
        cx: &mut Context<Self>,
    ) -> Option<gpui::FocusHandle> {
        // The page of a pane just opened is still being made, and the pane is drawn with it only
        // later: its address line is made here.
        let opened_empty = self.machines.in_view_is_local()
            && self
                .web
                .as_ref()
                .is_some_and(|web| web.unavailable().is_none())
            && self
                .state
                .pane(pane_id)
                .is_some_and(|pane| pane.url.as_deref().is_none_or(Self::is_blank_url));
        if opened_empty {
            self.web_address_field(pane_id, cx);
        }
        let ui = self.panes.get(pane_id)?;
        let field: Option<Entity<crate::composer_field::ComposerField>> = ui.web.address.clone();
        let surface = ui.web.surface.clone();
        let typed = field
            .as_ref()
            .is_some_and(|field| !field.read(cx).draft().text().is_empty());
        let url = self
            .web
            .as_ref()
            .and_then(|web| web.get(pane_id))
            .map(|page| page.state().url);
        if should_focus_address(typed, url.as_deref())
            && let Some(field) = field
        {
            return Some(field.focus_handle(cx));
        }
        surface.map(|surface| surface.focus_handle(cx))
    }
}

fn should_focus_address(typed: bool, url: Option<&str>) -> bool {
    !typed && url.is_none_or(Workbench::is_blank_url)
}

/// What `note_web` was told on this thread, for the tests: they cannot make a page to ask.
#[cfg(test)]
pub(crate) mod noted {
    use super::PersonInput;
    use std::cell::RefCell;

    thread_local!(static SAID: RefCell<Vec<(String, PersonInput)>> = const { RefCell::new(Vec::new()) });

    pub(super) fn add(pane_id: &str, input: PersonInput) {
        SAID.with_borrow_mut(|said| said.push((pane_id.to_owned(), input)));
    }

    /// What was said since the last call.
    pub(crate) fn take() -> Vec<(String, PersonInput)> {
        SAID.take()
    }
}

#[cfg(test)]
mod tests {
    use super::noted;
    use crate::{
        avatar_settings_ui, folder_flow,
        workbench::{
            Workbench,
            machines::{form, testing},
            quit,
            sheet_keys_tests::ask_to_uninstall,
        },
    };
    use gpui::{Context, Focusable, TestAppContext};
    use soyeht_client::{
        Event,
        r#move::{Held, Sheet},
        quit_rule::Quit,
        web_host::PersonInput,
    };
    use soyeht_protocol::{ProjectTrust, WebNavigationAction};

    type Step = fn(&mut Workbench, &mut Context<Workbench>);

    #[gpui::test]
    fn a_web_pane_just_opened_takes_the_keyboard_in_its_address(cx: &mut TestAppContext) {
        for (url, in_address) in [(None, true), (Some("https://example.com/"), false)] {
            let (signals, _heard) = async_channel::unbounded();
            let registry = crate::web_page::WebRegistry::new("p".into(), 0, signals);
            let mut shot = testing::snapshot("web");
            shot.panes[0].url = url.map(str::to_owned);
            testing::window(cx, false).update(cx, |this, cx| {
                this.web = Some(registry);
                testing::tell(this, vec![Event::Connected(shot)], cx);
                let given = this.input_focus("t", cx);
                let address = this.panes.of("t").web.address.clone();
                let address = address.map(|field| field.focus_handle(cx));
                assert_eq!(address == Some(given), in_address, "{url:?}");
            });
        }
    }

    #[gpui::test]
    fn a_page_is_covered_while_any_sheet_of_the_window_is_shown(cx: &mut TestAppContext) {
        let sheets: [(&str, Step, Step); 8] = [
            (
                "trust",
                |this, cx| {
                    let undecided = Event::ProjectTrust {
                        workspace_ids: vec!["w".to_owned()],
                        trust: ProjectTrust::Undecided,
                    };
                    testing::tell(this, vec![undecided], cx);
                },
                |this, _| this.state.defer_trust_prompt(),
            ),
            (
                "uninstall",
                |this, _| ask_to_uninstall(this),
                |this, _| this.uninstall.cancel(),
            ),
            (
                "pairing",
                |this, _| {
                    this.state.open_pairing();
                },
                |this, _| this.state.pairing.close(),
            ),
            (
                "avatar",
                |this, cx| avatar_settings_ui::open_sheet(this, "w", cx),
                avatar_settings_ui::close,
            ),
            (
                "folder picker",
                |this, cx| folder_flow::open(this, |_, _, _| {}, cx),
                folder_flow::close,
            ),
            ("add a machine", form::open, form::cancel),
            (
                "move",
                |this, _| this.moving = Some(Held::shown(Sheet::new("t", "Laptop", "", &[]), "t")),
                |this, _| this.moving = None,
            ),
            (
                "quit",
                |this, _| this.quit.rule = Quit::Asking(String::new()),
                |this, cx| quit::answer(this, false, cx),
            ),
        ];
        let workbench = testing::window(cx, false);
        workbench.update(cx, |this, cx| {
            assert!(!this.web_covered());
            for (name, open, close) in sheets {
                open(this, cx);
                assert!(this.web_covered(), "{name} is shown");
                close(this, cx);
                assert!(!this.web_covered(), "{name} is closed");
            }
        });
    }

    #[gpui::test]
    fn an_address_sent_is_the_persons_use_of_the_pane(cx: &mut TestAppContext) {
        let workbench = testing::window(cx, false);
        noted::take();
        workbench.update(cx, |this, cx| this.web_go("t", "example.com", cx));
        assert_eq!(noted::take(), [("t".to_owned(), PersonInput::Address)]);
        workbench.update(cx, |this, cx| this.web_go("t", "  ", cx));
        assert!(noted::take().is_empty(), "nothing was sent");
    }

    #[gpui::test]
    fn a_step_of_the_pane_is_the_persons_use_of_it(cx: &mut TestAppContext) {
        let workbench = testing::window(cx, false);
        noted::take();
        for action in [
            WebNavigationAction::Back,
            WebNavigationAction::Forward,
            WebNavigationAction::Reload,
        ] {
            workbench.update(cx, |this, cx| this.web_step("t", action.clone(), cx));
            assert_eq!(noted::take(), [("t".to_owned(), PersonInput::PaneControl)]);
        }
    }

    #[gpui::test]
    fn choosing_a_web_option_counts_as_the_persons_press(cx: &mut TestAppContext) {
        let workbench = testing::window(cx, false);
        noted::take();
        workbench.update(cx, |this, cx| this.choose_web_option("t", 1, 0, cx));
        assert_eq!(noted::take(), [("t".to_owned(), PersonInput::Press)]);
    }

    #[gpui::test]
    fn a_person_signal_requests_focus_only_when_the_local_machine_is_in_view(
        cx: &mut TestAppContext,
    ) {
        for remote in [false, true] {
            let workbench = testing::window(cx, remote);
            workbench.update(cx, |this, cx| {
                this.focus_request = None;
                this.web_signal(&crate::web_page::Signal::Person("p1".into()), cx);
                assert_eq!(
                    this.focus_request.as_deref(),
                    (!remote).then_some("p1"),
                    "remote={remote}"
                );
            });
        }
    }

    #[test]
    fn may_change_web_panes_ignores_unrelated_events_and_catches_web_changes() {
        let note = |name| Event::Notification {
            name,
            params: serde_json::json!({}),
        };
        use soyeht_protocol::EventName as E;
        for ev in [
            note(E::PaneUpdate),
            note(E::UsageChanged),
            note(E::TaskCreated),
            Event::Usage(Vec::new()),
        ] {
            assert!(!Workbench::may_change_web_panes(&[ev]));
        }
        for ev in [
            Event::Connected(soyeht_client::Snapshot::default()),
            note(E::PaneCreated),
            note(E::PaneClosed),
            note(E::WebNavigated),
            note(E::WebAgentDriving),
        ] {
            assert!(Workbench::may_change_web_panes(&[ev]));
        }
    }

    #[gpui::test]
    fn web_pane_drawn_is_true_only_when_local_selected_and_shown(cx: &mut TestAppContext) {
        testing::window(cx, false).update(cx, |this, cx| {
            let mut shot = testing::snapshot("web");
            let mut other_ws = shot.workspaces[0].clone();
            other_ws.workspace_id = "other".into();
            let mut other_pane = shot.panes[0].clone();
            (other_pane.pane_id, other_pane.workspace_id) = ("o".into(), "other".into());
            shot.workspaces.push(other_ws);
            shot.panes.push(other_pane);
            testing::tell(this, vec![Event::Connected(shot)], cx);
            assert!(this.web_pane_drawn("t") && !this.web_pane_drawn("o"));
            this.destination = crate::destination::Destination::Tasks;
            assert!(!this.web_pane_drawn("t"));
        });
        testing::window(cx, true).update(cx, |this, cx| {
            testing::tell(this, vec![Event::Connected(testing::snapshot("web"))], cx);
            assert!(!this.web_pane_drawn("t"));
        });
    }

    #[test]
    fn web_focus_targets_address_bar_for_empty_and_about_blank_pages() {
        for blank in [None, Some(""), Some("about:blank")] {
            assert!(super::should_focus_address(false, blank), "{blank:?}");
            assert!(!super::should_focus_address(true, blank), "{blank:?}");
        }
        assert!(!super::should_focus_address(
            false,
            Some("https://example.com/")
        ));
    }
}
