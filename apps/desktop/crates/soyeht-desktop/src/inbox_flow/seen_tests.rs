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
use gpui::{Context, Entity, TestAppContext, VisualTestContext};
use serde_json::{Value, json};
use soyeht_client::{
    Connection, Event, State,
    machines::MachineId,
    needs_you::{self, Filter},
};
use soyeht_protocol::{EventName, WorkspacePaneLayoutAxis};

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
            let remote = window.machines.rows(None).last().map(|row| row.id.clone());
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

/// A window that draws the workspace `w`, with `t` and `a` at work in it, and has the workspace
/// `other`.
fn at_work(cx: &mut TestAppContext) -> (Entity<Workbench>, &mut VisualTestContext) {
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
    let drawn = testing::draw(cx, &window);
    (window, drawn)
}

/// Does something to the window and draws the frame that follows.
fn then<T>(
    window: &Entity<Workbench>,
    drawn: &mut VisualTestContext,
    act: impl FnOnce(&mut Workbench, &mut Context<Workbench>) -> T,
) -> T {
    let done = window.update(drawn, |this, cx| {
        cx.notify();
        act(this, cx)
    });
    drawn.run_until_parked();
    done
}

/// What the list says of a pane of this computer.
fn needs_the_person(window: &Workbench, pane_id: &str) -> bool {
    let rows = local(window).needs_you_rows();
    let row = rows.iter().find(|row| row.pane_id == pane_id).unwrap();
    row.state == needs_you::State::NeedsYou
}

/// Whether what ends in `pane_id` in `situation` is seen; none when this client has no such one.
fn seen(cx: &mut TestAppContext, situation: &str, pane_id: &str) -> Option<bool> {
    // Both panes are in view first: the situation takes them away, or does not.
    let (window, drawn) = at_work(cx);
    let entered = then(&window, drawn, |this, cx| {
        enter(situation, pane_id, this, cx)
    });
    if !entered {
        return None;
    }
    if situation.starts_with("window_") {
        // No frame says otherwise once the window is behind another one or minimised.
        drawn.deactivate_window();
        drawn.run_until_parked();
    }
    Some(window.update(drawn, |this, cx| {
        testing::tell_local(this, vec![told(pane_id, "w", "idle"), turn_ended()], cx);
        !needs_the_person(this, pane_id)
    }))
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

/// The zoom is on a new pane that waits for its place, so the stage draws the others.
#[gpui::test]
fn the_panes_behind_a_zoom_that_has_no_pane_to_draw_are_seen(cx: &mut TestAppContext) {
    let (window, drawn) = at_work(cx);
    then(&window, drawn, |this, cx| {
        let axis = WorkspacePaneLayoutAxis::Horizontal;
        this.state.expect_split(9, "t", axis).unwrap();
        testing::tell(this, vec![told("new", "w", "working")], cx);
        zoom_on(this, "new");
    });
    then(&window, drawn, |this, cx| {
        assert!(this.stage.zoom.is_zoomed());
        testing::tell(this, vec![told("t", "w", "idle")], cx);
        assert!(!needs_the_person(this, "t"));
    });
}

/// The form that starts an agent covers the panes, and gives way to them while the engine is away.
#[gpui::test]
fn the_panes_drawn_in_place_of_a_form_are_seen(cx: &mut TestAppContext) {
    let (window, drawn) = at_work(cx);
    then(&window, drawn, |this, cx| this.open_start(cx));
    then(&window, drawn, |this, cx| {
        testing::tell(this, vec![told("t", "w", "idle")], cx);
        assert!(needs_the_person(this, "t"), "behind the form");
        testing::tell(this, vec![Event::Disconnected("gone".to_owned())], cx);
    });
    then(&window, drawn, |this, _| {
        this.state.connection = Connection::Connected;
        assert!(!needs_the_person(this, "t"), "drawn while the form was not");
    });
}

/// Choosing the row of a terminal goes to its pane, whatever the window shows, and it is the one
/// thing a row does (contract 24, section 1.1).
#[gpui::test]
fn choosing_the_row_of_a_terminal_opens_its_pane(cx: &mut TestAppContext) {
    let (window, drawn) = at_work(cx);
    then(&window, drawn, |this, cx| {
        this.state.select_workspace("other");
        this.destination = Destination::Tasks;
        testing::tell(this, vec![told("t", "w", "waiting_for_you")], cx);
        super::toggle(this, cx);
        this.inbox.as_mut().unwrap().set_filter(Filter::NeedsYou);
        super::request_open(this, cx);
    });
    window.update(drawn, |this, _| {
        assert_eq!(this.state.focused_pane().unwrap().pane_id, "t");
        assert_eq!(this.state.selected_workspace().unwrap().workspace_id, "w");
        assert_eq!(this.destination, Destination::Agents);
    });
}
