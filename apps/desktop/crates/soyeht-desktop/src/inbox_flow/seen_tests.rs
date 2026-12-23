//! What "a view shows the pane" means in this window (contract 24, section 2), asked of the window
//! itself: it is drawn in each situation of `inView` of `contracts/vectors/needs-you.json`, a harness
//! stops working in its terminal and an agent ends its turn, and both are read or not.

use crate::{
    destination::Destination,
    workbench::{
        Workbench,
        machines::{self, testing},
    },
};
use gpui::{Context, Entity, TestAppContext};
use serde_json::{Value, json};
use soyeht_client::{Event, State, machines::MachineId, needs_you};
use soyeht_protocol::EventName;

const VECTOR: &str = include_str!("../../../../../../contracts/vectors/needs-you.json");

/// The engine tells the terminal `t` (a harness runs in it) or the agent `a`, in `state`.
fn told(pane_id: &str, workspace: &str, state: &str) -> Event {
    let mode = if pane_id == "a" { "agent" } else { "terminal" };
    Event::Notification {
        name: EventName::PaneUpdated,
        params: json!({ "eventId": "9", "at": "now", "pane": {
            "paneId": pane_id, "workspaceId": workspace, "name": pane_id, "cwd": "/not-here/work",
            "mode": mode, "state": state, "source": "osc", "confidence": 0.9, "phrase": "",
            "generation": 1, "cols": 80, "rows": 24, "record": false,
            "terminalHarness": { "id": "harness", "name": "Harness" }
        }}),
    }
}

fn turn_ended() -> Event {
    Event::Notification {
        name: EventName::PaneTurnEnded,
        params: json!({ "eventId": "9", "at": "now", "paneId": "a", "stopReason": "end_turn" }),
    }
}

fn zoom_on(window: &mut Workbench, pane_id: &str) {
    window.state.focus_pane(pane_id);
    window.stage.zoom.toggle(Some(pane_id));
    window.stage.zoom_workspace = Some("w".to_owned());
}

/// Puts the window in a situation of `pane_id`. False for one this client does not have.
fn enter(
    situation: &str,
    pane_id: &str,
    window: &mut Workbench,
    cx: &mut Context<Workbench>,
) -> bool {
    match situation {
        "in_view" | "window_behind" | "window_minimised" => {}
        "other_workspace" => window.state.select_workspace("other"),
        "place_without_panes" => window.destination = Destination::Tasks,
        "place_of_other_panes" => window.destination = Destination::Editor,
        "zoomed" => zoom_on(window, pane_id),
        "another_pane_zoomed" => zoom_on(window, if pane_id == "a" { "t" } else { "a" }),
        "other_machine" => {
            let remote = window.machines.rows().last().map(|row| row.id.clone());
            machines::switch(window, &remote.unwrap(), cx);
        }
        // The panes of this client are never stacked in tabs.
        "tab_not_open" => return false,
        other => panic!("{other}"),
    }
    true
}

/// The state of the local machine, in view or not.
fn local(window: &Workbench) -> &State {
    if window.machines.in_view_is_local() {
        &window.state
    } else {
        window.machines.parked_state(&MachineId::local()).unwrap()
    }
}

/// Whether what ends in `pane_id` in `situation` is seen; none when this client has no such one.
fn seen(cx: &mut TestAppContext, situation: &str, pane_id: &str) -> Option<bool> {
    let window: Entity<Workbench> = testing::window(cx, false);
    let other = json!({ "eventId": "9", "at": "now", "workspace": { "workspaceId": "other",
        "name": "other", "path": "/not-here/other", "layout": {} } });
    let open = vec![
        Event::Notification {
            name: EventName::WorkspaceCreated,
            params: other,
        },
        told("t", "w", "working"),
        told("a", "w", "working"),
    ];
    window.update(cx, |this, cx| testing::tell_local(this, open, cx));
    // Both panes are in view first: the situation takes them away, or does not.
    let drawn = testing::draw(cx, &window);
    let entered = window.update(drawn, |this, cx| {
        cx.notify();
        enter(situation, pane_id, this, cx)
    });
    if !entered {
        return None;
    }
    drawn.run_until_parked();
    if situation.starts_with("window_") {
        // No frame says otherwise once the window is behind another one or minimised.
        drawn.deactivate_window();
        drawn.run_until_parked();
    }
    let rows = window.update(drawn, |this, cx| {
        testing::tell_local(this, vec![told(pane_id, "w", "idle"), turn_ended()], cx);
        local(this).needs_you_rows()
    });
    let row = rows.iter().find(|row| row.pane_id == pane_id).unwrap();
    Some(row.state != needs_you::State::NeedsYou)
}

#[gpui::test]
fn a_view_shows_a_pane_when_the_shared_vector_says(cx: &mut TestAppContext) {
    let vector: Value = serde_json::from_str(VECTOR).unwrap();
    let cases = vector["inView"].as_array().unwrap();
    let mut without = Vec::new();
    for case in cases {
        let situation = case["situation"].as_str().unwrap();
        for pane_id in ["t", "a"] {
            match seen(cx, situation, pane_id) {
                Some(seen) => assert_eq!(json!(seen), case["seen"], "{situation}: {pane_id}"),
                None => without.push(situation),
            }
        }
    }
    assert_eq!(without, ["tab_not_open"; 2]);
}
