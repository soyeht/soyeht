use super::machines::{self, form, testing};
use crate::{composer_field::new_field, destination::Destination, theme::ThemeName};
use gpui::TestAppContext;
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
