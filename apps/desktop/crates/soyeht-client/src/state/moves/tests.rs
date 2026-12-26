use super::*;
use crate::{
    Event,
    testing::{event, pane_json, vector, workspace_json},
};
use serde_json::json;
use soyeht_protocol::{EventName, client_policy::MOVE_THIS_COMPUTER};

/// The computer whose moves a state holds.
const HERE: &str = "Mac Studio";

fn state_with(move_of_pane: Value, open: Value) -> State {
    let snapshot = crate::Snapshot {
        workspaces: vec![serde_json::from_value(workspace_json("w")).unwrap()],
        panes: vec![{
            let mut pane = pane_json("p", "w", "agent");
            pane["move"] = move_of_pane;
            serde_json::from_value(pane).unwrap()
        }],
        moves: serde_json::from_value(open).unwrap(),
        cursor: 1,
        ..crate::Snapshot::default()
    };
    let mut state = State::default();
    state.apply(Event::Connected(snapshot));
    state
}

fn peer() -> Value {
    json!({"engineId": "e2", "name": "Linux box"})
}

fn committed_source() -> State {
    state_with(
        json!({"moveId": "m1", "state": "committed", "peer": peer()}),
        json!([{"moveId": "m1", "side": "source", "state": "committed", "paneId": "p", "peer": peer()}]),
    )
}

fn updated(state: &mut State, fields: Value) {
    let mut params = json!({"eventId": "9", "at": "2026-12-17T10:00:00Z", "side": "source"});
    for (key, value) in fields.as_object().unwrap() {
        params[key] = value.clone();
    }
    state.apply(Event::Notification {
        name: EventName::MoveUpdated,
        params,
    });
}

#[test]
fn a_committed_source_is_a_record_with_its_words_and_not_an_unfinished_move() {
    let state = committed_source();
    let record = state.move_record("p").unwrap();
    assert_eq!(record.peer.name, "Linux box");
    // The window did not see the commit, so it has no time to say.
    assert_eq!(record.text, "Moved to Linux box.");
    assert!(state.unfinished_moves(&[], HERE).is_empty());
    assert!(state.move_chip("p").is_none());
}

#[test]
fn the_time_of_the_commit_the_window_saw_is_said_on_the_record() {
    let mut state = committed_source();
    let now = crate::timestamp::format(crate::timestamp::now() as i64 - 300);
    updated(
        &mut state,
        json!({"moveId": "m1", "state": "committed", "paneId": "p", "peer": peer(), "at": now}),
    );
    assert_eq!(
        state.move_record("p").unwrap().text,
        "Moved to Linux box, 5m ago"
    );
}

#[test]
fn the_record_keeps_its_time_from_the_snapshot_after_a_restart() {
    let now = crate::timestamp::format(crate::timestamp::now() as i64 - 300);
    let state = state_with(
        json!({"moveId": "m1", "state": "committed", "peer": peer(), "at": now}),
        json!([]),
    );
    assert_eq!(
        state.move_record("p").unwrap().text,
        "Moved to Linux box, 5m ago"
    );
}

#[test]
fn a_move_that_waits_is_unfinished_until_it_is_final() {
    let mut state = state_with(
        json!({"moveId": "m2", "state": "prepared", "peer": peer()}),
        json!([{"moveId": "m2", "side": "source", "state": "prepared", "paneId": "p", "peer": peer()}]),
    );
    let unfinished = state.unfinished_moves(&[], HERE);
    assert_eq!(unfinished.len(), 1);
    assert_eq!(unfinished[0].text, "A move to Linux box didn't finish.");
    assert_eq!(unfinished[0].pane_id.as_deref(), Some("p"));
    updated(
        &mut state,
        json!({"moveId": "m2", "state": "released", "reason": "cancelled"}),
    );
    assert!(state.unfinished_moves(&[], HERE).is_empty());
}

#[test]
fn the_move_this_window_runs_is_in_progress_and_not_unfinished() {
    let state = state_with(
        json!({"moveId": "m2", "state": "prepared", "peer": peer()}),
        json!([{"moveId": "m2", "side": "source", "state": "prepared", "paneId": "p", "peer": peer()}]),
    );
    assert!(state.unfinished_moves(&["m2"], HERE).is_empty());
    assert_eq!(state.unfinished_moves(&["m9"], HERE).len(), 1);
}

#[test]
fn an_unfinished_move_names_the_computer_it_goes_to_on_both_sides() {
    let vector = vector("move");
    let cases = vector["unfinished"].as_array().unwrap();
    assert!(cases.len() >= 3);
    for case in cases {
        let state = state_with(
            json!(null),
            json!([{
                "moveId": "m3", "side": case["side"], "state": case["state"], "paneId": "p",
                "peer": {"engineId": "e2", "name": case["peer"]},
            }]),
        );
        let here = case["here"].as_str().unwrap_or(MOVE_THIS_COMPUTER);
        let open = state.unfinished_moves(&[], here);
        assert_eq!(open.len(), 1, "{case}");
        assert_eq!(open[0].text, case["text"], "{case}");
    }
}

#[test]
fn the_chip_says_the_engines_phase_and_else_the_panes_phrase() {
    let mut state = state_with(
        json!({"moveId": "m2", "state": "preparing", "peer": peer()}),
        json!([]),
    );
    assert_eq!(state.move_chip("p").as_deref(), Some(""));
    state.apply(event(
        EventName::MoveProgress,
        json!({"moveId": "m2", "phase": "packing", "done": 0, "total": 0}),
    ));
    assert_eq!(state.move_chip("p").as_deref(), Some("Packing the work"));
    state.apply(event(
        EventName::MoveProgress,
        json!({"moveId": "m2", "phase": "sending", "done": 12000000, "total": 40000000}),
    ));
    assert_eq!(state.move_chip("p").as_deref(), Some("Sending 12 of 40 MB"));
}

/// A state whose pane `p` started an arrival: the engine cleared `Pane.move` and wrote
/// `Pane.arrival`.
fn started_arrival(arrival: Value) -> State {
    let mut state = state_with(json!(null), json!([]));
    let mut pane = pane_json("p", "w", "agent");
    pane["arrival"] = arrival;
    state.apply(Event::Connected(crate::Snapshot {
        workspaces: vec![serde_json::from_value(workspace_json("w")).unwrap()],
        panes: vec![serde_json::from_value(pane).unwrap()],
        cursor: 2,
        ..crate::Snapshot::default()
    }));
    state
}

#[test]
fn an_arrival_says_where_from_how_it_continued_and_what_the_target_warned_of() {
    // The engine keeps the arrival on the pane, so a window that never saw the move draws it.
    let at = crate::timestamp::format(crate::timestamp::now() as i64 - 300);
    let state = started_arrival(json!({
        "moveId": "m4", "peer": peer(), "at": at, "continuation": "package",
        "warnings": [{"kind": "model_not_offered"}],
    }));
    let arrival = state.move_arrival("p", "Mac Studio").unwrap();
    assert_eq!(arrival.marker, "Moved here from Linux box, 5m ago");
    assert_eq!(
        arrival.lines,
        [
            "The last 6 messages are handed over",
            "Mac Studio doesn't offer the model this session used, so the agent uses its own default.",
        ]
    );
    assert_eq!(arrival.peer.name, "Linux box");
}

#[test]
fn an_arrival_that_kept_its_own_session_says_so_and_has_no_warning_to_add() {
    let state = started_arrival(json!({"moveId": "m4", "peer": peer(), "continuation": "native"}));
    let arrival = state.move_arrival("p", "Here").unwrap();
    assert_eq!(arrival.marker, "Moved here from Linux box");
    assert_eq!(
        arrival.lines,
        ["The conversation continues with its own memory"]
    );
}

#[test]
fn an_arrival_that_has_not_started_is_not_drawn_and_the_events_do_not_make_one() {
    let mut state = state_with(
        json!({"moveId": "m4", "state": "arrived", "peer": peer()}),
        json!([{"moveId": "m4", "side": "target", "state": "arrived", "paneId": "p", "peer": peer()}]),
    );
    assert!(state.move_arrival("p", "Here").is_none());
    updated(
        &mut state,
        json!({
            "moveId": "m4", "side": "target", "state": "started", "paneId": "p", "peer": peer(),
            "continuation": "native",
        }),
    );
    assert!(
        state.move_arrival("p", "Here").is_none(),
        "the pane says it, not the event"
    );
    assert!(state.unfinished_moves(&[], HERE).is_empty());
}

#[test]
fn a_pane_that_is_in_no_move_has_nothing_to_say() {
    let state = state_with(json!(null), json!([]));
    assert!(state.move_chip("p").is_none());
    assert!(state.move_record("p").is_none());
    assert!(state.move_arrival("p", "Here").is_none());
}

#[test]
fn the_times_of_the_newest_moves_are_kept_and_the_oldest_is_let_go_of() {
    let mut state = committed_source();
    let now = crate::timestamp::format(crate::timestamp::now() as i64 - 300);
    let committed = |id: &str| json!({"moveId": id, "state": "committed", "paneId": "p", "peer": peer(), "at": now});
    updated(&mut state, committed("m1"));
    assert_eq!(
        state.move_record("p").unwrap().text,
        "Moved to Linux box, 5m ago"
    );
    for number in 0..CAPS_HELD_MOVE_NOTES {
        updated(&mut state, committed(&format!("other{number}")));
    }
    assert_eq!(
        state.move_record("p").unwrap().text,
        "Moved to Linux box.",
        "past {CAPS_HELD_MOVE_NOTES} moves the oldest time is gone"
    );
}

#[test]
fn remembered_move_choices_survive_open_updates_and_clear_when_final() {
    let mut state = state_with(json!(null), json!([]));
    let choice = crate::r#move::Choice {
        pane_id: "p".to_owned(),
        workspace_id: "ws-1".to_owned(),
        trust_worktree: true,
        ..crate::r#move::Choice::default()
    };
    state.remember_move_choice("m1", choice.clone());
    updated(
        &mut state,
        json!({"moveId": "m1", "state": "prepared", "paneId": "p", "peer": peer()}),
    );
    assert_eq!(state.move_choice("m1"), Some(choice));
    updated(
        &mut state,
        json!({"moveId": "m1", "state": "released", "paneId": "p", "peer": peer()}),
    );
    assert_eq!(state.move_choice("m1"), None);
}
