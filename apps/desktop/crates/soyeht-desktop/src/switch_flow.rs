//! The harness switch as the Mac's popover does it: the person picks a harness, then a model and
//! an effort, then confirms with "Restart conversation with ...". Nothing is sent until then.
//! The choices are `soyeht_client::switch::Draft`, which lasts as long as the popover is open;
//! this holds it with the popover's search field and sends what it asks for. The popover stays
//! until the engine starts the switch, so that a refusal is read where it was asked.

use crate::composer_field::{ComposerEvent, ComposerField, new_field};
use crate::{open_menu::Menu, workbench::Workbench};
use gpui::{Context, Entity};
use soyeht_client::{
    Command,
    account::AccountAction,
    switch::{self, Draft},
};
use soyeht_protocol::HarnessInfo;

/// What the open switch popover has chosen so far, and its search field.
pub struct SwitchDraft {
    pub choices: Draft,
    /// The search field above the list of harnesses.
    pub search: Entity<ComposerField>,
}

impl Workbench {
    /// The popover of `pane_id` has just opened: it starts on the default harness, and asks the
    /// engine for fresh readiness and for the models of that harness.
    pub(crate) fn begin_switch(&mut self, pane_id: &str, cx: &mut Context<Self>) {
        let search = new_field(self.theme.palette(), cx);
        cx.observe(&search, |_, _, cx| cx.notify()).detach();
        cx.subscribe(&search, |this, _, event: &ComposerEvent, cx| {
            if *event == ComposerEvent::Dismiss {
                this.close_menu(cx);
            }
        })
        .detach();
        self.state.clear_switch_refusal(pane_id);
        let (choices, requests) = Draft::open(&self.state, pane_id);
        self.switch = Some(SwitchDraft { choices, search });
        for request in requests {
            self.send(request);
        }
        if self
            .switch
            .as_ref()
            .is_some_and(|draft| draft.choices.harness.is_some())
        {
            cx.notify();
        }
    }

    /// The draft of the open popover of `pane_id`, if that is the popover that is open.
    pub(crate) fn switch_draft(&self, pane_id: &str) -> Option<&SwitchDraft> {
        self.switch.as_ref().filter(|draft| {
            draft.choices.pane_id == pane_id
                && self.menus.is_open(&Menu::Harness(pane_id.to_owned()))
        })
    }

    /// Chooses the default harness when the one chosen cannot start (or none is), as the Mac
    /// does each time it opens and each time the list changes.
    pub(crate) fn choose_first_harness(&mut self, cx: &mut Context<Self>) {
        let Some(pane_id) = self
            .switch
            .as_ref()
            .map(|draft| draft.choices.pane_id.clone())
        else {
            return;
        };
        if !self.menus.is_open(&Menu::Harness(pane_id)) {
            self.switch = None;
            return;
        }
        let Some(draft) = self.switch.as_mut() else {
            return;
        };
        if let Some(request) = draft.choices.settle(&self.state) {
            self.send(request);
            cx.notify();
        }
    }

    /// The person picked `harness` in the list: the model and effort start over, and the models
    /// of the harness are fetched when it can start.
    pub(crate) fn choose_switch_harness(&mut self, harness: &str, cx: &mut Context<Self>) {
        let Some(draft) = self.switch.as_mut() else {
            return;
        };
        self.state.clear_switch_refusal(&draft.choices.pane_id);
        if let Some(request) = draft.choices.choose_harness(&self.state, harness) {
            self.send(request);
        }
        cx.notify();
    }

    /// Changes what the open popover asks for.
    fn change_switch(&mut self, change: impl FnOnce(&mut Draft), cx: &mut Context<Self>) {
        if let Some(draft) = self.switch.as_mut() {
            change(&mut draft.choices);
        }
        cx.notify();
    }

    pub(crate) fn choose_switch_model(&mut self, model: Option<String>, cx: &mut Context<Self>) {
        self.change_switch(|choices| choices.choose_model(model), cx);
    }

    pub(crate) fn choose_switch_effort(&mut self, effort: String, cx: &mut Context<Self>) {
        self.change_switch(|choices| choices.choose_effort(effort), cx);
    }

    pub(crate) fn toggle_switch_models(&mut self, cx: &mut Context<Self>) {
        self.change_switch(Draft::toggle_models, cx);
    }

    /// Asks for the harnesses again after they could not be read.
    pub(crate) fn retry_harnesses(&mut self, cx: &mut Context<Self>) {
        self.send(Command::LoadHarnesses { rescan: false });
        cx.notify();
    }

    /// Scans the machine for installed agents again.
    pub(crate) fn rescan_harnesses(&mut self, cx: &mut Context<Self>) {
        self.send(Command::LoadHarnesses { rescan: true });
        cx.notify();
    }

    /// Whether the harness chosen in the popover can be switched to now.
    pub(crate) fn switch_target(&self, pane_id: &str) -> Option<&HarnessInfo> {
        self.switch_draft(pane_id)?.choices.target(&self.state)
    }

    /// Confirms the switch: the pane restarts on the chosen harness and the conversation is
    /// handed over. The popover stays until the engine starts the switch or refuses it.
    pub(crate) fn confirm_switch(&mut self, pane_id: &str, clicks: usize, cx: &mut Context<Self>) {
        if !switch::may_end(clicks) {
            return;
        }
        let Some(request) = self
            .switch_draft(pane_id)
            .and_then(|draft| draft.choices.confirm(&self.state))
        else {
            return;
        };
        if self.send(request) {
            self.state.switch_sent(pane_id);
        }
        cx.notify();
    }

    /// What an open popover does about what the engine just said: it closes when its rows would
    /// move (a switch started, a sign-in completed), and else says a refusal itself.
    pub(crate) fn settle_switch(&mut self, cx: &mut Context<Self>) {
        let Some((pane_id, outdated)) = self.switch.as_ref().map(|draft| {
            let choices = &draft.choices;
            (choices.pane_id.clone(), choices.outdated(&self.state))
        }) else {
            return;
        };
        if self.switch_draft(&pane_id).is_none() {
            return;
        }
        if outdated {
            self.close_menu(cx);
        } else {
            self.state.keep_refusal_in_popover(&pane_id);
        }
    }
}

impl Workbench {
    /// Asks for the models of `harness` again after they could not be read.
    pub(crate) fn retry_catalogue(&mut self, harness: &str, cx: &mut Context<Self>) {
        self.send(Command::LoadCatalogue {
            harness: harness.to_owned(),
        });
        cx.notify();
    }

    /// Runs one thing the account section offers; the engine runs the sign-in in a terminal pane
    /// next to the agent and restarts the session afterwards, so the conversation stays. Signing
    /// out is asked first.
    pub(crate) fn run_account_action(
        &mut self,
        pane_id: &str,
        action: &AccountAction,
        clicks: usize,
        cx: &mut Context<Self>,
    ) {
        if !switch::may_end(clicks) {
            return;
        }
        if *action == AccountAction::SignOut {
            self.panes.of(pane_id).signing_out = true;
        } else {
            self.send(action.command(pane_id));
        }
        self.close_menu(cx);
        cx.notify();
    }

    /// The answer to the question signing out asked.
    pub(crate) fn answer_sign_out(&mut self, pane_id: &str, out: bool, cx: &mut Context<Self>) {
        self.panes.of(pane_id).signing_out = false;
        if out {
            self.send(AccountAction::SignOut.command(pane_id));
        }
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{pane_ui::Asked, prefs::Section, workbench::machines::testing};
    use gpui::{AppContext, Modifiers, MouseButton, MouseDownEvent, MouseUpEvent, TestAppContext};
    use serde_json::json;
    use soyeht_client::{
        Engine, Error, Event, HarnessList,
        machines::{MachineId, Set},
    };
    use soyeht_protocol::EventName;

    fn ready_harness(id: &str) -> HarnessInfo {
        testing::typed(json!({
            "id": id, "name": id, "available": true, "capabilities": [], "options": [],
            "authMethods": [], "source": "built_in", "setupState": "ready",
        }))
    }

    /// A window with the agent pane `t` running `claude`, its harness popover open.
    fn with_popover(cx: &mut TestAppContext) -> Entity<Workbench> {
        let workbench = testing::window(cx, false);
        let mut snapshot = testing::snapshot("agent");
        snapshot.panes[0].agent = Some(testing::typed(json!({
            "harness": "claude", "version": "1", "fingerprint": "f", "options": [],
            "authMethods": [], "queue": [], "draft": false, "role": "worker",
            "canSignOut": true,
        })));
        workbench.update(cx, |this, cx| {
            let listed =
                || Event::Harnesses(vec![ready_harness("claude"), ready_harness("codex")], None);
            // The window's connection asked for the list, and so does this one: the engine
            // answers each read, and the newest answer is the one taken.
            testing::tell(
                this,
                vec![Event::Connected(snapshot), listed(), listed()],
                cx,
            );
            this.toggle_menu(Menu::Harness("t".into()), cx);
        });
        workbench
    }

    fn open(workbench: &Entity<Workbench>, cx: &mut TestAppContext) -> bool {
        cx.read(|cx| workbench.read(cx).switch_draft("t").is_some())
    }

    /// A switch event of the pane; the ones that carry no reason ignore it.
    fn switch_event(name: EventName) -> Event {
        let params = json!({"eventId": "1", "at": "now", "paneId": "t", "fromHarness": "claude",
            "toHarness": "codex", "reason": "Not signed in.", "restored": true});
        Event::Notification { name, params }
    }

    #[gpui::test]
    fn the_popover_stays_until_the_switch_starts_and_the_pane_says_the_rest(
        cx: &mut TestAppContext,
    ) {
        let workbench = with_popover(cx);
        workbench.update(cx, |this, cx| this.confirm_switch("t", 1, cx));
        cx.run_until_parked();
        assert!(open(&workbench, cx), "nothing has started yet");
        cx.read(|cx| assert!(workbench.read(cx).state.switch_is_sent("t")));

        let started = switch_event(EventName::PaneHarnessSwitchStarted);
        workbench.update(cx, |this, cx| testing::tell(this, vec![started], cx));

        assert!(!open(&workbench, cx), "the person is not held waiting");
        assert!(testing::draws(cx, &workbench, "harness-switch-starting"));

        let failed = switch_event(EventName::PaneHarnessSwitchFailed);
        workbench.update(cx, |this, cx| testing::tell(this, vec![failed], cx));

        assert!(testing::draws(cx, &workbench, "harness-switch-failed"));
    }

    #[gpui::test]
    fn a_refusal_is_said_inside_the_popover(cx: &mut TestAppContext) {
        let workbench = with_popover(cx);
        let refused = Event::SwitchRefused {
            pane_id: "t".into(),
            cause: "pane_busy".into(),
            reason: "Another agent operation is pending".into(),
        };
        workbench.update(cx, |this, cx| {
            this.confirm_switch("t", 1, cx);
            testing::tell(this, vec![refused], cx);
        });

        assert!(open(&workbench, cx), "nothing started");
        cx.read(|cx| assert_eq!(workbench.read(cx).state.problem(), None));
        assert!(testing::draws(cx, &workbench, "switch-harness-refusal"));
    }

    #[gpui::test]
    fn signing_out_is_asked_first(cx: &mut TestAppContext) {
        let workbench = with_popover(cx);
        workbench.update(cx, |this, cx| {
            this.run_account_action("t", &AccountAction::SignOut, 1, cx);
        });

        assert!(!open(&workbench, cx), "the question takes over");
        cx.read(|cx| {
            let pane = workbench.read(cx).panes.get("t").unwrap();
            assert_eq!(
                pane.question().map(|(_, asked)| asked),
                Some(Asked::SignOut)
            );
        });
        workbench.update(cx, |this, cx| this.answer_sign_out("t", false, cx));
        cx.read(|cx| {
            let pane = workbench.read(cx).panes.get("t").unwrap();
            assert_eq!(pane.question(), None);
        });
    }

    /// Clicks what the window draws as `selector`, as the `clicks`th click in a row.
    fn click(
        workbench: &Entity<Workbench>,
        selector: &'static str,
        clicks: usize,
        cx: &mut TestAppContext,
    ) {
        let window = testing::draw(cx, workbench);
        let position = window.debug_bounds(selector).expect(selector).center();
        let button = MouseButton::Left;
        window.simulate_event(MouseDownEvent {
            position,
            button,
            click_count: clicks,
            ..Default::default()
        });
        window.simulate_event(MouseUpEvent {
            position,
            button,
            click_count: clicks,
            ..Default::default()
        });
        window.run_until_parked();
    }

    #[gpui::test]
    fn the_second_click_of_a_double_click_ends_nothing(cx: &mut TestAppContext) {
        let workbench = with_popover(cx);
        click(&workbench, "switch-confirm-t", 2, cx);
        cx.read(|cx| assert!(!workbench.read(cx).state.switch_is_sent("t")));

        // A choice and at once the confirm button: two clicks in two places, each a first one.
        workbench.update(cx, |this, cx| this.choose_switch_effort("low".into(), cx));
        click(&workbench, "switch-confirm-t", 1, cx);
        cx.read(|cx| assert!(workbench.read(cx).state.switch_is_sent("t")));

        workbench.update(cx, |this, cx| {
            this.run_account_action("t", &AccountAction::SignOut, 2, cx);
        });
        cx.read(|cx| {
            let asked = workbench
                .read(cx)
                .panes
                .get("t")
                .and_then(|pane| pane.question());
            assert_eq!(asked, None);
        });
    }

    #[gpui::test]
    fn the_retry_of_the_harness_list_sends_the_read(cx: &mut TestAppContext) {
        let workbench = testing::window(cx, false);
        workbench.update(cx, |this, cx| {
            this.toggle_menu(Menu::Settings, cx);
            this.select_section(Section::Harnesses, cx);
            // The connection asked for the list, and so did Preferences.
            this.apply(vec![Event::HarnessesFailed, Event::HarnessesFailed], cx);
            assert_eq!(this.state.harness_list(None), HarnessList::Failed);
        });
        let window = testing::draw(cx, &workbench);
        let retry = window.debug_bounds("harness-load-retry").unwrap().center();
        window.simulate_click(retry, Modifiers::default());
        workbench.update(window, |this, _| {
            assert_eq!(this.state.harness_list(None), HarnessList::Loading);
        });
    }

    #[gpui::test]
    fn a_new_connection_of_a_machine_out_of_view_reads_its_list(cx: &mut TestAppContext) {
        let workbench = testing::window(cx, true);
        workbench.update(cx, |this, cx| {
            let connected = || Event::Connected(testing::snapshot("terminal"));
            let listed = |this: &Workbench| {
                let state = this.machines.parked_state(&MachineId::local());
                state.map(|state| state.harness_list(None))
            };
            testing::tell_local(this, vec![connected(), Event::HarnessesFailed], cx);
            assert_eq!(listed(this), Some(HarnessList::Failed));
            testing::tell_local(this, vec![connected()], cx);
            assert_eq!(listed(this), Some(HarnessList::Loading));
        });
    }

    #[gpui::test]
    fn a_harness_read_the_queue_refuses_says_that_it_failed(cx: &mut TestAppContext) {
        let (engine, inbox) = Engine::start("no-engine.sock".into());
        // With nobody to tell, the worker ends at its first failure and its queue refuses.
        drop(inbox);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
        while !matches!(engine.send(Command::LoadUsage), Err(Error::Disconnected)) {
            assert!(
                std::time::Instant::now() < deadline,
                "the queue never refused"
            );
            std::thread::yield_now();
        }
        let (_, events) = async_channel::unbounded();
        let workbench = cx.new(|cx| Workbench::new(Set::replay(engine, events), cx));
        workbench.update(cx, |this, cx| {
            // The connection asks for the list, and the queue refuses the read.
            testing::tell(
                this,
                vec![Event::Connected(testing::snapshot("terminal"))],
                cx,
            );
            assert_eq!(this.state.harness_list(None), HarnessList::Failed);
        });
    }

    #[gpui::test]
    fn a_closed_switch_popover_does_not_load_catalogues_on_later_events(cx: &mut TestAppContext) {
        let workbench = with_popover(cx);
        workbench.update(cx, |this, cx| {
            this.dismiss_menu(cx);
            assert!(this.switch.is_none());
            this.sent.clear();
            let updated =
                Event::Harnesses(vec![ready_harness("claude"), ready_harness("gemini")], None);
            testing::tell(this, vec![updated], cx);
            assert!(
                !this
                    .sent
                    .iter()
                    .any(|cmd| matches!(cmd, Command::LoadCatalogue { .. }))
            );
        });
    }

    #[gpui::test]
    fn typing_in_switch_search_notifies_workbench(cx: &mut TestAppContext) {
        let workbench = with_popover(cx);
        let window = testing::draw(cx, &workbench);
        let notified = std::rc::Rc::new(std::cell::Cell::new(false));
        let flag = std::rc::Rc::clone(&notified);
        let _sub = window.update(|_, cx| cx.observe(&workbench, move |_, _| flag.set(true)));
        let search = workbench.read_with(window, |this, _| {
            this.switch_draft("t").unwrap().search.clone()
        });
        search.update(window, |field, cx| field.insert("codex", cx));
        window.run_until_parked();
        assert!(notified.get());
    }
}
