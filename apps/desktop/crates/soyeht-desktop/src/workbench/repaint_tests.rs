use super::*;
use crate::workbench::machines::testing;
use gpui::Entity;
use std::{cell::Cell, rc::Rc};

/// Set when the window asks to be drawn again; a test clears it before what it looks at.
pub(super) fn repaints(cx: &mut gpui::TestAppContext, of: &Entity<Workbench>) -> Rc<Cell<bool>> {
    let asked = Rc::new(Cell::new(false));
    let seen = asked.clone();
    cx.update(|cx| cx.observe(of, move |_, _| seen.set(true)).detach());
    asked
}

#[gpui::test]
fn turn_clock_repaints_only_when_agent_panes_are_shown(cx: &mut gpui::TestAppContext) {
    let workbench = testing::agent_window(cx);
    let hits = repaints(cx, &workbench);
    workbench.update(cx, |this, cx| {
        let working = Event::Notification {
            name: soyeht_protocol::EventName::PaneStateChanged,
            params: serde_json::json!({"eventId": "1", "at": "now", "paneId": "t",
                "state": "working", "confidence": 1.0, "phrase": "", "source": "osc"}),
        };
        testing::tell(this, vec![working], cx);
        assert!(this.turn_clock_ticks());
    });
    cx.run_until_parked();
    hits.set(false);
    testing::pass(cx, loops::CLOCK_BEAT);
    assert!(hits.get());
    for dest in [Destination::Tasks, Destination::Editor] {
        workbench.update(cx, |this, _| this.destination = dest);
        hits.set(false);
        testing::pass(cx, loops::CLOCK_BEAT);
        assert!(!hits.get(), "{dest:?}");
    }
}

#[gpui::test]
fn what_a_hidden_agent_says_repaints_only_under_the_open_picker(cx: &mut gpui::TestAppContext) {
    let workbench = testing::window(cx, false);
    let mut told = testing::snapshot("agent");
    let (mut workspace, mut pane) = (told.workspaces[0].clone(), told.panes[0].clone());
    workspace.workspace_id = "far".into();
    (pane.pane_id, pane.workspace_id) = ("h".into(), "far".into());
    told.workspaces.push(workspace);
    told.panes.push(pane);
    workbench.update(cx, |this, cx| {
        testing::tell(this, vec![Event::Connected(told)], cx)
    });
    cx.run_until_parked();
    let painted = repaints(cx, &workbench);
    let says = |seq: &str| Event::Notification {
        name: soyeht_protocol::EventName::PaneUpdate,
        params: serde_json::json!({"eventId": seq, "at": "now", "paneId": "h", "generation": 1,
            "kind": "agent_message_chunk", "seq": seq, "localId": seq, "text": "hi", "complete": true}),
    };
    workbench.update(cx, |this, cx| testing::tell(this, vec![says("1")], cx));
    cx.run_until_parked();
    assert!(!painted.get(), "nothing on screen has it");
    workbench.update(cx, crate::inbox_flow::begin);
    cx.run_until_parked();
    painted.set(false);
    workbench.update(cx, |this, cx| testing::tell(this, vec![says("2")], cx));
    cx.run_until_parked();
    assert!(painted.get(), "the picker has a line of it");
}

#[gpui::test]
fn usage_panel_repaints_once_a_minute_while_it_is_shown(cx: &mut gpui::TestAppContext) {
    let workbench = testing::window(cx, false);
    let hits = repaints(cx, &workbench);
    workbench.update(cx, |this, cx| {
        this.open_usage(soyeht_protocol::UsageProvider::Claude, cx)
    });
    cx.run_until_parked();
    hits.set(false);
    (0..59).for_each(|_| testing::pass(cx, loops::CLOCK_BEAT));
    assert!(!hits.get());
    testing::pass(cx, loops::CLOCK_BEAT);
    assert!(hits.get());
    workbench.update(cx, |this, cx| {
        this.select_section(crate::prefs::Section::Harnesses, cx)
    });
    cx.run_until_parked();
    hits.set(false);
    (0..60).for_each(|_| testing::pass(cx, loops::CLOCK_BEAT));
    assert!(!hits.get());
}
