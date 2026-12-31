use super::{
    Workbench,
    machines::{self, form, testing},
};
use crate::{composer_field::new_field, destination::Destination, theme::ThemeName};
use gpui::{Context, TestAppContext};
use soyeht_client::{
    Command, Engine, Error, Event,
    machines::{MachineId, Set},
    pairing::{Event as PairEvent, Refusal},
};
use std::time::Duration;

fn stopped_roster() -> machines::Roster {
    let (engine, unreached) = Engine::start("no-engine.sock".into());
    drop(unreached);
    let focus = Command::Focus { pane_id: "".into() };
    while engine.send(Command::LoadUsage).is_ok() || engine.send(focus.clone()).is_ok() {
        std::thread::sleep(Duration::from_millis(1));
    }
    machines::Roster::new(Set::replay(engine, async_channel::unbounded().1))
}

#[gpui::test]
fn staging_finishes_on_parked_machine_without_touching_in_view(cx: &mut TestAppContext) {
    let file = std::env::temp_dir().join(format!("soyeht-parked-{}.txt", std::process::id()));
    std::fs::write(&file, "hello").unwrap();
    let wb = testing::agent_window(cx);
    let remote = wb.update(cx, |this, cx| {
        let remote = this.machines.rows(None)[1].id.clone();
        this.attach_paths("t", vec![file.clone()], cx);
        assert!(this.staged("t").unwrap().is_preparing());
        machines::switch(this, &remote, cx);
        testing::tell(this, vec![Event::Connected(testing::snapshot("agent"))], cx);
        remote
    });
    cx.run_until_parked();
    wb.update(cx, |this, cx| {
        assert!(this.staged("t").is_none());
        machines::switch(this, &MachineId::local(), cx);
        let staged = this.staged("t").unwrap();
        assert!(!staged.is_preparing() && staged.items().len() == 1);
        machines::switch(this, &remote, cx);
        this.attach_paths("t", vec![file.clone()], cx);
        machines::switch(this, &MachineId::local(), cx);
        (0..2).for_each(|_| form::remove(this, &remote, 1, cx));
    });
    cx.run_until_parked();
    let count = wb.read_with(cx, |w, _| w.staged("t").unwrap().items().len());
    assert_eq!(count, 1);
    let _ = std::fs::remove_file(file);
}

#[gpui::test]
fn waiting_pairing_row_draws_failure_note_when_sheet_is_closed(cx: &mut TestAppContext) {
    let wb = testing::window(cx, false);
    wb.update(cx, |this, cx| {
        this.destination = Destination::Phone;
        testing::tell_of_devices(this, cx);
        let (request_id, refusal) = ("r".into(), Refusal::of(&Error::Disconnected));
        let ev = Event::Pairing(PairEvent::DecideFailed {
            request_id,
            refusal,
        });
        testing::tell(this, vec![ev], cx);
    });
    assert!(testing::draws(cx, &wb, "pairing-waiting-note"));
}

#[gpui::test]
fn failed_web_navigation_reverts_address_bar_unless_typed_since(cx: &mut TestAppContext) {
    testing::window(cx, false).update(cx, |this, cx| {
        let mut shot = testing::snapshot("web");
        shot.panes[0].url = Some("https://example.com/".into());
        testing::tell(this, vec![Event::Connected(shot)], cx);
        let field = new_field(this.theme.palette(), cx);
        this.panes.of("t").web.address = Some(field.clone());
        this.panes.of("t").web.shown = "https://example.com/".into();
        field.update(cx, |f, cx| f.replace("ftp://bad", cx));
        let cmd = Command::NavigateWeb {
            pane_id: "t".into(),
            url: Some("ftp://bad".into()),
            action: None,
        };
        let failed = cmd.failure(&Error::Disconnected).unwrap();
        testing::tell(this, vec![failed.clone()], cx);
        assert_eq!(field.read(cx).draft().text(), "https://example.com/");
        field.update(cx, |f, cx| f.replace("https://newer.test/", cx));
        testing::tell(this, vec![failed], cx);
        assert_eq!(field.read(cx).draft().text(), "https://newer.test/");
        this.machines = stopped_roster();
        field.update(cx, |f, cx| f.replace("ftp://offline", cx));
        this.web_go("t", "ftp://offline", cx);
        assert_eq!(field.read(cx).draft().text(), "https://example.com/");
    });
}

#[gpui::test]
fn skill_and_loop_forms_clear_submitting_on_disconnect_and_reconnect(cx: &mut TestAppContext) {
    let wb = testing::agent_window(cx);
    wb.update(cx, |this, cx| {
        let pane = this.state.pane("t").unwrap().clone();
        this.begin_skill(cx);
        let form = this.prefs.skill_form.as_ref().unwrap();
        let (name, desc) = (form.name.clone(), form.description.clone());
        name.update(cx, |f, cx| f.replace("review", cx));
        desc.update(cx, |f, cx| f.replace("Checks", cx));
        this.ensure_loop_form(&pane, cx);
        let prompt = this.loop_form("t").unwrap().prompt.clone();
        prompt.update(cx, |f, cx| f.replace("keep me", cx));
        this.toggle_loop("t", cx);
        for event in [
            Event::Disconnected("lost".into()),
            Event::Connected(testing::snapshot("agent")),
        ] {
            this.create_skill(cx);
            this.apply_loop(&pane, cx);
            assert!(this.prefs.skill_form.as_ref().unwrap().submitting.is_some());
            assert!(this.loop_form("t").unwrap().submitting.is_some());
            testing::tell(this, vec![event], cx);
            assert!(this.prefs.skill_form.as_ref().unwrap().submitting.is_none());
            assert!(this.loop_form("t").unwrap().submitting.is_none());
            assert_eq!(name.read(cx).draft().text(), "review");
            assert_eq!(prompt.read(cx).draft().text(), "keep me");
        }
    });
}

#[gpui::test]
fn check_again_and_unwritable_preferences_report_in_banner(cx: &mut TestAppContext) {
    let dir = std::env::temp_dir().join(format!("soyeht-pref-fail-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("client-preferences.json").join("blocked")).unwrap();
    testing::window(cx, true).update(cx, |this, cx| {
        this.machines = stopped_roster();
        machines::check_again(this, &MachineId::local(), cx);
        assert!(this.state.problem().is_some());
        this.state.dismiss_problem();
        this.preferences = Some(dir.clone());
        this.select_theme(ThemeName::NeoMilk, cx);
        assert!(this.theme == ThemeName::NeoMilk && this.state.problem().is_some());
        this.state.dismiss_problem();
        this.decline_login_start(cx);
        assert!(this.state.problem().is_some());
    });
    let _ = std::fs::remove_dir_all(&dir);
}

/// The engine answers request `ticket`, then says the pane it opened.
fn answer_open_mode(
    this: &mut Workbench,
    ticket: u64,
    id: &str,
    mode: Option<&str>,
    cx: &mut Context<Workbench>,
) {
    let mut pane = serde_json::to_value(this.state.pane("t")).unwrap();
    pane["paneId"] = id.into();
    if let Some(mode) = mode {
        pane["mode"] = mode.into();
    }
    let created = Event::Notification {
        name: soyeht_protocol::EventName::PaneCreated,
        params: serde_json::json!({"eventId": id, "at": "now", "pane": pane}),
    };
    let pane_id = id.into();
    testing::tell(this, vec![Event::Opened { ticket, pane_id }, created], cx);
}

fn answer_open(this: &mut Workbench, ticket: u64, id: &str, cx: &mut Context<Workbench>) {
    answer_open_mode(this, ticket, id, None, cx);
}

/// The requests sent so far that `is` picks.
fn sent(this: &Workbench, is: impl Fn(&Command) -> bool) -> usize {
    this.sent.iter().filter(|command| is(command)).count()
}

/// The ticket of the last request.
fn last_ticket(this: &Workbench) -> u64 {
    this.sent.last().and_then(Command::ticket).unwrap()
}

#[gpui::test]
fn late_open_after_destination_change_and_hidden_pane_keys_target(cx: &mut TestAppContext) {
    use super::input::KeyTarget;

    let wb = testing::window(cx, false);
    let window = testing::draw(cx, &wb);
    wb.update_in(window, |this, window, cx| {
        this.state.focus_pane("t");
        window.focus(&this.focus, cx);
        assert_eq!(
            this.keys_target(window, cx),
            Some(KeyTarget::Terminal("t".into()))
        );
        // Editor place hides the terminal: keys must not reach it.
        this.select_destination(Destination::Editor, cx);
        assert_eq!(this.keys_target(window, cx), None);

        // Opening a terminal then switching destination keeps destination and focus.
        this.select_destination(Destination::Agents, cx);
        this.open_pane(None, cx);
        let ticket = last_ticket(this);
        this.select_destination(Destination::Tasks, cx);
        answer_open(this, ticket, "t2", cx);
        assert_eq!(this.destination, Destination::Tasks);
        assert_eq!(this.state.focused_pane().unwrap().pane_id, "t");

        // Two terminals opened one after the other, both answers late, person still: second wins.
        this.select_destination(Destination::Agents, cx);
        this.open_pane(None, cx);
        let first = last_ticket(this);
        this.open_pane(None, cx);
        let second = last_ticket(this);
        answer_open(this, first, "a1", cx);
        assert_eq!(this.state.focused_pane().unwrap().pane_id, "a1");
        answer_open(this, second, "a2", cx);
        assert_eq!(this.state.focused_pane().unwrap().pane_id, "a2");
    });
}

#[gpui::test]
fn pending_split_web_open_and_close_deduplicate_without_blocking_new_terminals(
    cx: &mut TestAppContext,
) {
    use soyeht_protocol::WorkspacePaneLayoutAxis as Axis;

    testing::window(cx, false).update(cx, |this, cx| {
        this.state.focus_pane("t");
        this.sent.clear();
        // Second split of the same pane while pending does nothing; failure frees it.
        this.split_focused(Axis::Horizontal, cx);
        this.split_focused(Axis::Vertical, cx);
        let splits = sent(this, |c| matches!(c, Command::CreateTerminal { .. }));
        assert_eq!(splits, 1);
        assert!(this.state.split_pending("t"));
        let split_ticket = last_ticket(this);
        testing::tell(
            this,
            vec![Event::OpenFailed {
                ticket: split_ticket,
            }],
            cx,
        );
        assert!(!this.state.split_pending("t"));

        // Opening two terminals via open_pane is NOT blocked.
        this.open_pane(None, cx);
        this.open_pane(None, cx);
        let total = sent(this, |c| matches!(c, Command::CreateTerminal { .. }));
        assert_eq!(total, 3);

        // Web open is deduplicated while pending and freed on failure.
        this.open_web(cx);
        this.open_web(cx);
        assert!(this.state.web_open_pending("w"));
        assert_eq!(sent(this, |c| matches!(c, Command::OpenWeb { .. })), 1);
        let web_ticket = last_ticket(this);
        testing::tell(this, vec![Event::OpenFailed { ticket: web_ticket }], cx);
        assert!(!this.state.web_open_pending("w"));

        // Closing a pane twice while in flight neither re-asks nor re-sends.
        this.sent.clear();
        this.close_pane("t");
        assert!(this.state.is_closing("t"));
        this.request_close_pane("t", cx);
        assert!(this.panes.get("t").is_none_or(|ui| ui.closing.is_none()));
        assert_eq!(sent(this, |c| matches!(c, Command::ClosePane { .. })), 1);
    });
}

#[gpui::test]
fn opening_a_pane_hidden_by_the_current_place_switches_to_agents(cx: &mut TestAppContext) {
    testing::window(cx, false).update(cx, |this, cx| {
        for (place, id, mode) in [
            (Destination::Editor, "t2", None),
            (Destination::Terminal, "a1", Some("agent")),
        ] {
            this.select_destination(place, cx);
            this.open_pane(None, cx);
            answer_open_mode(this, last_ticket(this), id, mode, cx);
            assert_eq!(this.destination, Destination::Agents);
            let shown = this.focused_pane_shown().map(|pane| pane.pane_id.as_str());
            assert_eq!(shown, Some(id));
        }
    });
}

#[gpui::test]
fn a_pane_that_could_not_be_asked_for_changes_nothing_and_frees_the_form(cx: &mut TestAppContext) {
    testing::agent_window(cx).update(cx, |this, cx| {
        this.begin_skill(cx);
        let ticket = this.next_ticket();
        this.prefs.skill_form.as_mut().unwrap().submitting = Some(ticket);
        this.stage.zoom.toggle(Some("t"));
        this.toggle_menu(crate::open_menu::Menu::NewPane, cx);
        this.machines = stopped_roster();
        let cmd = this.state.open_pane_request("w".into(), None, None, ticket);
        this.send_open(cmd, ticket, cx);
        assert!(this.stage.zoom.is_zoomed());
        assert!(this.menus.is_open(&crate::open_menu::Menu::NewPane));
        assert!(this.prefs.skill_form.as_ref().unwrap().submitting.is_none());
    });
}
