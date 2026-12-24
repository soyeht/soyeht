use super::*;
use crate::{
    Error, Event, Result,
    attachments::Upload,
    testing::{pane_json, vector, workspace_json},
};
use serde_json::{Value, json};
use soyeht_protocol::{MoveManifest, MoveUpdatedEvent, Request};
use std::time::Duration;

use super::super::{
    Readiness,
    carrier::Checked,
    outcome::{Arrival, Cause, Outcome, Refused},
};

/// An engine no request reaches, which offered what it holds; none when it has not said.
struct Unreached(Option<Vec<Value>>);

impl Machine for Unreached {
    fn call(&self, _: &Request) -> Result<Value> {
        Err(Error::Disconnected)
    }
    fn upload(&self, _: &Request, _: &Upload) -> Result<Value> {
        Err(Error::Disconnected)
    }
    fn download(&self, _: &Request) -> Result<(Value, Vec<u8>)> {
        Err(Error::Disconnected)
    }
    fn capabilities(&self) -> Option<Vec<Value>> {
        self.0.clone()
    }
    fn next_update(&self, _: &str, _: Duration) -> Option<MoveUpdatedEvent> {
        None
    }
    fn prepared_manifest(&self, _: &str) -> Option<MoveManifest> {
        None
    }
}

fn computer(id: &str, offers: impl Into<Option<bool>>) -> Computer {
    let capabilities = offers.into().map(|offers| {
        if offers {
            vec![json!("session-move")]
        } else {
            Vec::new()
        }
    });
    Computer {
        peer: MovePeer {
            engine_id: id.to_owned(),
            name: format!("Computer {id}"),
        },
        name: format!("Computer {id}"),
        listed: format!("Computer {id}"),
        machine: Arc::new(Unreached(capabilities)),
    }
}

fn computers() -> Computers {
    Computers {
        source: Some(computer("e0", true)),
        others: vec![
            computer("e1", true),
            computer("e2", false),
            computer("e3", true),
        ],
    }
}

fn state_with(mode: &str, move_of_pane: Value, open: Value) -> State {
    let mut pane = pane_json("p", "w", mode);
    pane["move"] = move_of_pane;
    let mut state = State::default();
    state.apply(Event::Connected(crate::Snapshot {
        workspaces: vec![serde_json::from_value(workspace_json("w")).unwrap()],
        panes: vec![serde_json::from_value(pane).unwrap()],
        moves: serde_json::from_value(open).unwrap(),
        cursor: 1,
        ..crate::Snapshot::default()
    }));
    state
}

fn peer(id: &str) -> Value {
    json!({"engineId": id, "name": format!("Computer {id}")})
}

fn held() -> Held {
    let names = [("e1".to_owned(), "Computer e1".to_owned())];
    Held::shown(Sheet::new("p", "Claude Code", &names), "Agent")
}

fn checked() -> Checked {
    let workspace: soyeht_protocol::MoveWorkspace = serde_json::from_value(json!({
        "workspaceId": "one", "name": "one", "folder": "/work/one",
        "trust": "trusted", "harness": "ready",
    }))
    .unwrap();
    let summary = serde_json::from_value(json!({
        "branch": "feat/x", "head": "abc", "repoKey": "host/a/b", "origin": "https://host/a/b",
        "changedFiles": 3, "newFiles": 1, "estimatedBytes": "2048", "harness": "claude",
        "leftBehind": {"ignored": 0, "large": {"names": [], "count": 0},
                       "secret": {"names": [], "count": 0}},
        "turnRunning": false, "nativeLikely": true,
    }))
    .unwrap();
    Checked {
        summary,
        warnings: Vec::new(),
        target: soyeht_protocol::MoveTargetCheckResult {
            ready: true,
            refusals: Vec::new(),
            workspaces: vec![workspace],
            other_origins: Vec::new(),
            move_back: None,
            cloneable: None,
        },
    }
}

fn ready(held: &mut Held) {
    held.sheet.apply(Update::Checked {
        index: 0,
        answer: Ok(Box::new(checked())),
    });
}

/// The `menu` section of `contracts/vectors/move.json`, which the Mac passes too.
#[test]
fn the_row_works_or_says_why_not_as_the_vector_says() {
    for case in vector("move")["menu"]["cases"].as_array().unwrap() {
        let name = case["name"].as_str().unwrap();
        let engine = |found: &Value| Computer {
            name: found["name"].as_str().unwrap().to_owned(),
            ..computer("e", found["offers"].as_bool())
        };
        let computers = Computers {
            source: Some(engine(&case["source"])),
            others: case["others"]
                .as_array()
                .unwrap()
                .iter()
                .map(engine)
                .collect(),
        };
        let pane = &case["pane"];
        let held = match (pane["movedTo"].as_str(), pane["moving"].as_bool().unwrap()) {
            (Some(machine), _) => json!({"moveId": "m", "state": "committed",
                "peer": {"engineId": "e", "name": machine}}),
            (None, true) => json!({"moveId": "m", "state": "prepared", "peer": peer("e")}),
            (None, false) => Value::Null,
        };
        let mut state = state_with(pane["mode"].as_str().unwrap(), held, json!([]));
        if !case["connected"].as_bool().unwrap() {
            state.connection = Connection::Disconnected(String::new());
        }
        let reason = case["reason"].as_str().map(str::to_owned);
        let said = if case["offered"].as_bool().unwrap() {
            menu::Entry::Enabled
        } else {
            menu::Entry::Disabled(reason)
        };
        assert_eq!(
            pane_entry(&state, &computers, None, state.pane("p").unwrap()),
            said,
            "{name}"
        );
    }
}

fn unfinished(side: MoveSide, peer_id: &str) -> Unfinished {
    Unfinished {
        move_id: "m".to_owned(),
        pane_id: Some("p".to_owned()),
        side,
        state: MoveState::Committing,
        peer: Some(MovePeer {
            engine_id: peer_id.to_owned(),
            name: "x".to_owned(),
        }),
        text: String::new(),
    }
}

#[test]
fn a_move_can_be_finished_from_here_only_when_the_window_holds_its_other_end() {
    let all = computers();
    assert_eq!(
        all.holds_other_end(&unfinished(MoveSide::Source, "e3")),
        Some(2)
    );
    assert_eq!(
        all.holds_other_end(&unfinished(MoveSide::Source, "e9")),
        None
    );
    assert_eq!(
        all.holds_other_end(&unfinished(MoveSide::Target, "e1")),
        None
    );
}

#[test]
fn a_second_move_is_not_begun_while_one_is_open_and_shows_the_one_that_is() {
    let mut slot = Some(held());
    slot.as_mut().unwrap().shown = false;
    let began = begin(&mut slot, || panic!("the open move would be replaced"));
    assert!(!began);
    assert!(slot.as_ref().unwrap().shown);
    let mut free = None;
    assert!(begin(&mut free, || Some(held())));
    assert!(free.is_some());
}

#[test]
fn closing_ends_the_sheet_before_move_and_hides_it_behind_the_chip_after() {
    let mut held = held();
    ready(&mut held);
    assert!(held.press(Act::Close, true));
    let mut running = self::held();
    ready(&mut running);
    running.sheet.begin();
    assert!(!running.press(Act::Close, true));
    assert!(!running.shown);
    assert!(!running.press(Act::Reopen, true));
    assert!(running.shown);
}

#[test]
fn a_paused_sheet_is_not_closed_when_the_banner_would_not_find_the_move_again() {
    let mut paused = held();
    ready(&mut paused);
    named(&mut paused);
    self::paused(&mut paused);
    assert!(
        !paused.press(Act::Close, false),
        "a committed move has no banner"
    );
    assert!(!paused.press(Act::Cancel, false));
    assert!(matches!(
        paused.sheet.stage,
        Stage::Ended(Ended::Paused { .. })
    ));
    assert!(paused.press(Act::Close, true), "the banner finds it again");
}

#[test]
fn a_move_that_ends_behind_a_closed_sheet_says_so_unless_it_moved() {
    let mut running = held();
    ready(&mut running);
    running.sheet.begin();
    running.shown = false;
    let stopped = Outcome::Stopped {
        cause: Cause::ChangedSinceCapture,
        try_again: true,
    };
    assert!(!running.told(Update::Ended {
        index: 0,
        outcome: stopped
    }));
    assert!(running.shown, "the person has to read what happened");

    let mut moved = self::held();
    ready(&mut moved);
    moved.sheet.begin();
    moved.shown = false;
    let arrival = Arrival {
        pane_id: None,
        workspace_id: None,
        branch: None,
        warnings: Vec::new(),
        continuation: None,
        reason: None,
    };
    assert!(moved.told(Update::Ended {
        index: 0,
        outcome: Outcome::Moved(Box::new(arrival))
    }));
}

/// The carrier says the move of `held` ended with `outcome`; `true` when the window forgets it.
fn ends(held: &mut Held, outcome: Outcome) -> bool {
    held.told(Update::Ended { index: 0, outcome })
}

/// The carrier names the move of `held`.
fn named(held: &mut Held) {
    held.sheet.apply(Update::Report {
        index: 0,
        report: crate::r#move::Report::Move("m1".into()),
    });
}

/// The sheet of a running move, which ended with `outcome`.
fn ended_with(outcome: Outcome) -> Held {
    let mut held = held();
    ready(&mut held);
    held.sheet.begin();
    ends(&mut held, outcome);
    held
}

fn refused(reason: &str) -> Outcome {
    Outcome::Refused(Refused {
        side: MoveSide::Source,
        findings: vec![serde_json::from_value(json!({ "reason": reason })).unwrap()],
    })
}

#[test]
fn a_sheet_with_no_mover_does_not_go_to_pushing_with_nothing_to_push_with() {
    let mut held = ended_with(refused("too_large"));
    assert!(held.mover.is_none());
    held.press(Act::Push, true);
    assert!(
        matches!(held.sheet.stage, Stage::Ended(_)),
        "{:?}",
        held.sheet.stage
    );
}

#[test]
fn try_again_asks_the_computers_afresh_instead_of_returning_with_what_they_said() {
    let mut held = ended_with(Outcome::Stopped {
        cause: Cause::ChangedSinceCapture,
        try_again: true,
    });
    assert!(!held.press(Act::Back, true));
    assert_eq!(held.sheet.stage, Stage::Choosing);
    assert_eq!(held.sheet.candidates[0].readiness, Readiness::Checking);
    assert_eq!(held.sheet.chosen, None);
    assert!(!held.sheet.can_move());
}

#[test]
fn a_refusal_because_the_turn_runs_offers_to_stop_it_and_the_choice_carries_the_stop() {
    let mut held = ended_with(refused("turn_running"));
    let Stage::Ended(Ended::Refused { turn_running, .. }) = &held.sheet.stage else {
        panic!("not refused")
    };
    assert!(*turn_running);
    let (index, choice) = held.sheet.stop_and_move().unwrap();
    assert_eq!(index, 0);
    assert!(choice.stop_turn);
    assert_eq!(held.sheet.stage, Stage::Choosing);
}

#[test]
fn any_other_refusal_has_no_stop_the_turn_path() {
    let mut held = ended_with(refused("no_space"));
    assert!(held.sheet.stop_and_move().is_none());
}

/// The row of the pane `p` of `state`, with `open` as the window's open move.
fn row_of(state: &State, open: Option<&Held>) -> menu::Entry {
    pane_entry(state, &computers(), open, state.pane("p").unwrap())
}

fn dimmed_with_a_reason(entry: menu::Entry) -> bool {
    matches!(entry, menu::Entry::Disabled(Some(_)))
}

#[test]
fn a_terminal_shows_the_row_dimmed_with_its_reason() {
    let state = state_with("terminal", Value::Null, json!([]));
    assert!(dimmed_with_a_reason(row_of(&state, None)));
}

#[test]
fn a_pane_whose_source_copies_or_whose_sheet_is_open_is_moving_for_both_the_chip_and_the_row() {
    let copying = state_with(
        "agent",
        json!({"moveId": "m", "state": "preparing", "peer": peer("e1")}),
        json!([]),
    );
    assert!(copying.moving("p") && copying.move_chip("p").is_some());
    assert!(dimmed_with_a_reason(row_of(&copying, None)));
    let free = state_with("agent", Value::Null, json!([]));
    assert_eq!(row_of(&free, None), menu::Entry::Enabled);
    assert!(dimmed_with_a_reason(row_of(&free, Some(&held()))));
}

#[test]
fn an_arrival_that_has_not_started_is_moving_but_has_no_chip() {
    let state = state_with(
        "agent",
        json!({"moveId": "m", "state": "arrived", "peer": peer("e1")}),
        json!([{"moveId": "m", "side": "target", "state": "arrived", "paneId": "p", "peer": peer("e1")}]),
    );
    assert!(state.moving("p"));
    assert!(state.move_chip("p").is_none());
}

/// The sheet of `held` ends paused, the session left nowhere.
fn paused(held: &mut Held) {
    ends(held, Outcome::Paused(crate::r#move::Pause::Nowhere));
}

/// What the paused sheet of `held` offers.
fn offered(held: &Held) -> &[Action] {
    let Stage::Ended(Ended::Paused { actions, .. }) = &held.sheet.stage else {
        panic!("{:?}", held.sheet.stage);
    };
    actions
}

fn banner_state(side: &str, state: &str, moved_to: &str) -> State {
    state_with(
        "agent",
        json!({"moveId": "m1", "state": state, "peer": peer(moved_to)}),
        json!([{"moveId": "m1", "side": side, "state": state, "paneId": "p", "peer": peer(moved_to)}]),
    )
}

#[test]
fn the_banner_finds_a_move_again_before_its_commit_and_while_the_other_end_is_in_the_window() {
    let all = computers();
    for state in ["preparing", "prepared"] {
        assert!(
            finds_again(&banner_state("source", state, "e1"), &all, "p", "m1"),
            "{state}"
        );
    }
    let prepared = banner_state("source", "prepared", "e1");
    assert!(!finds_again(&prepared, &all, "p", "other"));
    // A move this computer holds the target of, and an end the window does not reach, are not
    // offered by the banner.
    let arrived = banner_state("target", "arrived", "e1");
    assert!(!finds_again(&arrived, &all, "p", "m1"));
    let unreached = banner_state("source", "prepared", "e9");
    assert!(!finds_again(&unreached, &all, "p", "m1"));
    assert!(!finds_again(&prepared, &Computers::default(), "p", "m1"));
    // A move that committed is not the banner's: the pane is its record, which finds it while its
    // "Bring it back" has a computer to ask.
    let committed = banner_state("source", "committed", "e1");
    assert!(finds_again(&committed, &all, "p", "m1"));
    assert!(!finds_again(&committed, &Computers::default(), "p", "m1"));
}

#[test]
fn a_paused_sheet_refuses_close_and_cancel_unless_the_move_is_found_again() {
    let mut held = held();
    ready(&mut held);
    assert!(
        !held.refuses(Act::Close, false),
        "before Move the sheet closes"
    );
    held.sheet.begin();
    paused(&mut held);
    for act in [Act::Close, Act::Cancel] {
        assert!(held.refuses(act, false));
        assert!(!held.refuses(act, true));
    }
    assert!(!held.refuses(Act::Reopen, false));
}

#[test]
fn a_sheet_over_an_engine_that_was_replaced_is_over_with_unless_its_move_has_begun() {
    // It lists the computer and began nothing: "Move" would name the engine that is gone.
    let mut open = held();
    ready(&mut open);
    assert!(!open.engine_changed("e2"), "an engine it does not list");
    assert!(open.engine_changed("e1"));

    // Paused on that computer: it is cancelled, and never finished on the engine that is there now.
    let began = || {
        let mut held = held();
        ready(&mut held);
        held.sheet.begin();
        named(&mut held);
        held
    };
    let mut held = began();
    paused(&mut held);
    assert!(!held.engine_changed("e1"));
    assert!(matches!(held.sheet.stage, Stage::Moving { .. }));
    paused(&mut held);
    assert_eq!(offered(&held), [Action::CancelMove, Action::Force]);

    // "Try again" is for the engines as they are: the person opens the sheet again.
    let mut held = began();
    assert!(!held.engine_changed("e1"));
    let cancelled = Outcome::Stopped {
        cause: Cause::Cancelled,
        try_again: true,
    };
    assert!(!ends(&mut held, cancelled));
    assert!(held.press(Act::Back, false));
}

#[test]
fn a_computer_that_is_no_end_of_the_move_changes_its_engine_and_the_move_keeps_its_choices() {
    let began = || {
        let mut held = Held::shown(
            Sheet::new("p", "Claude Code", &computers().names()),
            "Agent",
        );
        ready(&mut held);
        held.sheet.begin();
        named(&mut held);
        assert_eq!(held.sheet.chosen, Some(0));
        assert!(!held.engine_changed("e3"));
        held
    };
    let mut held = began();
    paused(&mut held);
    assert!(offered(&held).contains(&Action::Finish));
    // The turn is stopped and the move made again, to the computer that is as it was.
    let mut held = began();
    ends(&mut held, refused("turn_running"));
    assert!(!held.press(Act::StopAndMove, false));
    assert!(matches!(held.sheet.stage, Stage::Moving { .. }));
    // "Try again" would ask the engine that is there now by the name of the one that is gone.
    let mut held = began();
    ends(&mut held, refused("no_space"));
    assert!(held.press(Act::Back, false));
}

fn record_of(moved_to: &str) -> State {
    state_with(
        "agent",
        json!({"moveId": "m1", "state": "committed", "peer": peer(moved_to)}),
        json!([{"moveId": "m1", "side": "source", "state": "committed", "paneId": "p", "peer": peer(moved_to)}]),
    )
}

#[test]
fn bring_it_back_opens_the_sheet_on_the_record_over_the_computer_the_session_went_to() {
    let state = record_of("e3");
    let held = Held::bringing_back(&state, &computers(), "p", |_| {}).unwrap();
    assert!(held.shown && held.is_of("p"));
    assert_eq!(held.move_id(), Some("m1"));
    assert_eq!(held.sheet.chosen, Some(2));
    assert!(matches!(held.sheet.stage, Stage::Moving { .. }));
}

#[test]
fn bring_it_back_is_not_offered_where_the_record_is_not_or_its_computer_is_not_reached() {
    let all = computers();
    assert!(all.reaches(&record_move("e9")).is_none());
    assert!(Held::bringing_back(&record_of("e9"), &all, "p", |_| {}).is_none());
    // A pane that is no record, and a move that has not committed.
    let free = state_with("agent", Value::Null, json!([]));
    assert!(Held::bringing_back(&free, &all, "p", |_| {}).is_none());
    let copying = state_with(
        "agent",
        json!({"moveId": "m1", "state": "prepared", "peer": peer("e1")}),
        json!([]),
    );
    assert!(Held::bringing_back(&copying, &all, "p", |_| {}).is_none());
    assert_eq!(all.reaches(&record_move("e1")), Some(0));
}

fn record_move(moved_to: &str) -> MoveRecord {
    record_of(moved_to).move_record("p").unwrap()
}

#[test]
fn a_pause_closes_while_the_pane_is_the_record_of_that_move_and_not_otherwise() {
    let all = computers();
    let record = record_of("e1");
    assert!(finds_again(&record, &all, "p", "m1"));
    assert!(!finds_again(&record, &all, "p", "other"), "another move");
    assert!(!finds_again(&record, &all, "q", "m1"), "another pane");
    // A move that is still copying is found again by the banner, and by nothing else.
    let open = json!([{"moveId": "m2", "side": "source", "state": "prepared", "paneId": "p", "peer": peer("e1")}]);
    let copying = state_with(
        "agent",
        json!({"moveId": "m2", "state": "prepared", "peer": peer("e1")}),
        open,
    );
    assert!(finds_again(&copying, &all, "p", "m2"));
    let away = Computers {
        others: Vec::new(),
        ..computers()
    };
    assert!(
        !finds_again(&copying, &away, "p", "m2"),
        "the other end is not here"
    );
    // The record closes a paused sheet at "Close" and at "Cancel".
    let mut held = Held::bringing_back(&record, &all, "p", |_| {}).unwrap();
    paused(&mut held);
    let finds = finds_again(&record, &all, "p", "m1");
    assert!(held.press(Act::Close, finds));
}
