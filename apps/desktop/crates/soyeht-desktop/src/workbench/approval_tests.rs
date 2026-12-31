//! Tests for approval card arming, single-shot answering, and stale-target rejection.

use super::{
    approval::{ARMS_AFTER, Approval, Approvals},
    machines::testing::{self, pass},
};
use crate::{open_menu::Menu, workbench::Workbench};
use gpui::{Context, Entity, TestAppContext};
use serde_json::json;
use soyeht_client::{Command, Event, Snapshot};
use soyeht_protocol::{EventName, ProjectTrustChoice};
use std::time::{Duration, Instant};

type Press = fn(&mut Workbench, &mut Context<Workbench>);

const TICK: Duration = Duration::from_millis(1);

fn draw_frame(approvals: &mut Approvals, shown: &[Approval], now: Instant) {
    approvals.begin_frame();
    for target in shown {
        approvals.shown(target.clone(), now);
    }
    approvals.end_frame();
}

#[test]
fn card_arms_after_delay_and_redraw_does_not_restart() {
    let mut approvals = Approvals::default();
    let req = Approval::Permission("r1".into());
    let t0 = Instant::now();
    assert!(!approvals.may_answer(&req, t0));
    draw_frame(&mut approvals, std::slice::from_ref(&req), t0);
    assert!(!approvals.may_answer(&req, t0 + ARMS_AFTER - TICK));
    // Redrawing the same request must not push its arming deadline back.
    draw_frame(
        &mut approvals,
        std::slice::from_ref(&req),
        t0 + ARMS_AFTER / 2,
    );
    assert!(!approvals.may_answer(&req, t0 + ARMS_AFTER - TICK));
    assert!(approvals.may_answer(&req, t0 + ARMS_AFTER));
}

#[test]
fn hidden_or_replaced_card_is_forgotten_and_arms_afresh() {
    let mut approvals = Approvals::default();
    let r1 = Approval::Permission("r1".into());
    let r2 = Approval::Permission("r2".into());
    let t0 = Instant::now();
    draw_frame(&mut approvals, std::slice::from_ref(&r1), t0);
    assert!(approvals.may_answer(&r1, t0 + ARMS_AFTER));
    // A frame without r1 (pane hidden or replaced by r2) forgets r1 and starts r2 unarmed.
    let t1 = t0 + ARMS_AFTER;
    draw_frame(&mut approvals, std::slice::from_ref(&r2), t1);
    assert!(!approvals.may_answer(&r1, t1));
    assert!(!approvals.may_answer(&r2, t1 + ARMS_AFTER - TICK));
    assert!(approvals.may_answer(&r2, t1 + ARMS_AFTER));
    // Returning to r1 later starts a fresh arming window.
    let t2 = t1 + ARMS_AFTER;
    draw_frame(&mut approvals, std::slice::from_ref(&r1), t2);
    assert!(!approvals.may_answer(&r1, t2 + ARMS_AFTER - TICK));
    assert!(approvals.may_answer(&r1, t2 + ARMS_AFTER));
}

#[test]
fn answered_card_blocks_second_press_until_retry_is_allowed() {
    let mut approvals = Approvals::default();
    let target = Approval::Trust("w1".into());
    let t0 = Instant::now();
    draw_frame(&mut approvals, std::slice::from_ref(&target), t0);
    let armed = t0 + ARMS_AFTER;
    assert!(approvals.may_answer(&target, armed));
    approvals.mark_answered(&target);
    assert!(!approvals.may_answer(&target, armed));
    approvals.allow_retry();
    assert!(approvals.may_answer(&target, armed));
}

#[test]
fn key_press_requires_armed_non_held_press_for_same_option() {
    let mut approvals = Approvals::default();
    let req = Approval::Permission("r1".into());
    let t0 = Instant::now();
    draw_frame(&mut approvals, std::slice::from_ref(&req), t0);
    assert!(!approvals.key_down(&req, "allow", false, t0));
    assert!(!approvals.take_key_press(&req, "allow"));
    let armed = t0 + ARMS_AFTER;
    assert!(approvals.key_down(&req, "allow", false, armed));
    assert!(!approvals.key_down(&req, "allow", true, armed));
    assert!(!approvals.take_key_press(&req, "allow"));
    assert!(approvals.key_down(&req, "allow", false, armed));
    assert!(!approvals.take_key_press(&req, "deny"));
    assert!(approvals.key_down(&req, "allow", false, armed));
    assert!(approvals.take_key_press(&req, "allow"));
    assert!(!approvals.take_key_press(&req, "allow"));
}

/// A press on a card that has just appeared sends nothing; two presses later send one answer.
fn presses_send_once(cx: &mut TestAppContext, window: &Entity<Workbench>, press: Press) {
    testing::draw(cx, window);
    window.update(cx, |this, cx| {
        this.sent.clear();
        press(this, cx);
        assert!(this.sent.is_empty(), "the card has just appeared");
    });
    pass(cx, ARMS_AFTER);
    window.update(cx, |this, cx| {
        press(this, cx);
        press(this, cx);
        assert_eq!(this.sent.len(), 1, "one answer for two presses");
    });
}

fn permission_event(request_id: &str) -> Event {
    Event::Notification {
        name: EventName::PanePermissionRequested,
        params: json!({
            "eventId": "1", "at": "2026-01-01T00:00:00Z",
            "requestId": request_id, "paneId": "t", "generation": 1, "promptId": "p1",
            "title": "Run command", "detail": "",
            "options": [{"optionId": "allow", "name": "Allow", "kind": "allow_once"}],
            "expiresAt": "2099-01-01T00:00:00Z"
        }),
    }
}

/// The click that closes a sheet is often two, and the second must not fall on the card behind it:
/// the card's time starts when the sheet goes.
#[gpui::test]
fn a_permission_card_arms_in_sight_sends_once_and_retries_on_disconnect(cx: &mut TestAppContext) {
    let workbench = testing::agent_window(cx);
    workbench.update(cx, |this, cx| {
        testing::tell(this, vec![permission_event("r1")], cx);
        this.toggle_menu(Menu::Settings, cx);
    });
    testing::draw(cx, &workbench);
    pass(cx, ARMS_AFTER);
    workbench.update(cx, |this, _| this.menus.close());
    let press: Press = |this, cx| this.answer_permission("t", "r1", "allow", cx);
    presses_send_once(cx, &workbench, press);
    workbench.update(cx, |this, cx| {
        testing::tell(this, vec![Event::Disconnected("lost".into())], cx);
        press(this, cx);
        assert_eq!(this.sent.len(), 2, "disconnect allows answering again");
    });
}

#[gpui::test]
fn trust_prompt_ignores_unarmed_and_stale_workspace_presses(cx: &mut TestAppContext) {
    let workbench = testing::window(cx, false);
    let snapshot = Snapshot {
        workspaces: serde_json::from_value(json!([
            {"workspaceId": "w1", "name": "one", "path": "/one", "layout": {}},
            {"workspaceId": "w2", "name": "two", "path": "/two", "layout": {}}
        ]))
        .unwrap(),
        trust: serde_json::from_value(json!([
            {"workspaceId": "w1", "trust": "undecided"},
            {"workspaceId": "w2", "trust": "undecided"}
        ]))
        .unwrap(),
        ..Snapshot::default()
    };
    workbench.update(cx, |this, cx| {
        testing::tell(this, vec![Event::Connected(snapshot)], cx)
    });
    // The sheet asks about w1: a press for w2 sends nothing at any time.
    presses_send_once(cx, &workbench, |this, cx| {
        this.answer_trust_prompt("w2", ProjectTrustChoice::Trusted, cx);
        this.answer_trust_prompt("w1", ProjectTrustChoice::Trusted, cx);
    });
    workbench.update(cx, |this, _| {
        assert!(matches!(
            &this.sent[0],
            Command::SetProjectTrust { workspace_id, .. } if workspace_id == "w1"
        ));
    });
}

#[gpui::test]
fn pairing_decide_failed_allows_retrying_an_answered_card(cx: &mut TestAppContext) {
    let workbench = testing::window(cx, false);
    workbench.update(cx, |this, cx| {
        let target = Approval::Pairing("r".into());
        let t0 = Instant::now();
        draw_frame(&mut this.approvals, std::slice::from_ref(&target), t0);
        let armed = t0 + ARMS_AFTER;
        this.approvals.mark_answered(&target);
        assert!(!this.approvals.may_answer(&target, armed));
        let ev = Event::Pairing(soyeht_client::pairing::Event::DecideFailed {
            request_id: "r".into(),
            refusal: soyeht_client::pairing::Refusal::of(&soyeht_client::Error::Disconnected),
        });
        testing::tell(this, vec![ev], cx);
        assert!(this.approvals.may_answer(&target, armed));
    });
}
