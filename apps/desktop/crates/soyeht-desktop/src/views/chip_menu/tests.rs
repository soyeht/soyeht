use super::*;
use crate::workbench::machines::testing;
use gpui::{Render, Window};
use soyeht_client::Event;
use soyeht_protocol::{EventName, PaneSizedBy};

fn held(name: &str) -> PaneSizedBy {
    serde_json::from_value(serde_json::json!({
        "deviceId": "phone-1", "name": name, "since": "now", "cols": 80, "rows": 24,
    }))
    .unwrap()
}

fn pane_with(mode: &str, device: Option<&str>) -> Pane {
    let mut pane = testing::snapshot(mode).panes.remove(0);
    pane.sized_by = device.map(held);
    pane
}

#[test]
fn size_chip_shows_only_on_held_terminals_with_one_line_device_name() {
    let tip =
        |d: &str| format!("{d} shows this terminal at its own size. Click to take the size back.");
    assert_eq!(size_chip_text(&pane_with("terminal", None)), None);
    assert_eq!(size_chip_text(&pane_with("agent", Some("iPhone"))), None);
    assert_eq!(
        size_chip_text(&pane_with("terminal", Some("iPhone"))),
        Some(("Sized by iPhone".into(), tip("iPhone")))
    );
    assert_eq!(
        size_chip_text(&pane_with("terminal", Some("  Ana's\niPhone\r\tPro\x07  "))),
        Some(("Sized by Ana's iPhone Pro".into(), tip("Ana's iPhone Pro")))
    );
    assert_eq!(
        size_chip_text(&pane_with("terminal", Some("\n\t "))),
        Some(("Sized by Device".into(), tip("Device")))
    );
}

#[gpui::test]
fn clicking_the_size_chip_sends_release_size(cx: &mut gpui::TestAppContext) {
    struct Host(gpui::Entity<Workbench>);
    impl Render for Host {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().size_full().child(self.0.clone())
        }
    }
    let mut snapshot = testing::snapshot("terminal");
    let pane_id = snapshot.panes[0].pane_id.clone();
    snapshot.panes[0].sized_by = Some(held("iPhone"));
    let workbench = testing::window(cx, true);
    workbench.update(cx, |this, cx| {
        testing::tell(this, vec![Event::Connected(snapshot)], cx);
    });
    let (_, vcx) = cx.add_window_view(|_, _| Host(workbench.clone()));
    vcx.run_until_parked();
    let bounds = vcx.debug_bounds("pane-sized-by").expect("size chip drawn");
    vcx.simulate_click(bounds.center(), gpui::Modifiers::none());
    vcx.run_until_parked();
    let release = Command::ReleaseSize {
        pane_id: pane_id.clone(),
    };
    assert!(vcx.read(|cx| workbench.read(cx).sent.contains(&release)));
    let mut released = vcx.read(|cx| workbench.read(cx).state.pane(&pane_id).unwrap().clone());
    released.sized_by = None;
    let updated = Event::Notification {
        name: EventName::PaneUpdated,
        params: serde_json::json!({"eventId": "2", "at": "now", "pane": released}),
    };
    vcx.update(|_, cx| workbench.update(cx, |this, cx| testing::tell(this, vec![updated], cx)));
    vcx.run_until_parked();
    assert!(vcx.debug_bounds("pane-sized-by").is_none());
}

#[gpui::test]
fn a_menu_whose_button_is_disabled_closes(cx: &mut gpui::TestAppContext) {
    let mode = Menu::PaneMode {
        pane_id: "t".into(),
        config_id: "mode".into(),
    };
    for menu in [mode, Menu::KeepAwake] {
        let mut shot = testing::snapshot("agent");
        shot.panes[0].agent = Some(testing::typed(serde_json::json!({
            "harness": "h", "version": "1", "fingerprint": "f", "authMethods": [], "queue": [],
            "draft": false, "role": "worker", "options": [{
                "id": "mode", "name": "Mode", "type": "select", "category": "mode",
                "currentValue": "ask", "options": [{"value": "ask", "name": "Ask"}]
            }]
        })));
        let wb = testing::window(cx, false);
        wb.update(cx, |this, cx| {
            let lost = Event::Disconnected("lost".into());
            testing::tell(this, vec![Event::Connected(shot), lost], cx);
            this.toggle_menu(menu.clone(), cx);
            assert!(this.menus.is_open(&menu));
        });
        let window = testing::draw(cx, &wb);
        assert!(wb.read_with(window, |this, _| !this.menus.is_open(&menu)));
    }
}
