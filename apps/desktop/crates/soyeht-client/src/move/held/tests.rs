use super::*;
use crate::{
    Event,
    testing::{pane_json, vector, workspace_json},
};
use serde_json::{Value, json};
use soyeht_protocol::MoveState;
use std::{sync::mpsc::RecvTimeoutError, time::Duration};

use super::super::{
    Readiness,
    alone::tests::assert_offers,
    carrier::Checked,
    mover::tests::mover_in,
    outcome::{Arrival, Cause, Outcome, Refused},
    tests::script::{Rig, locked},
};

/// A computer that no request reaches, and whether it offers moves: none when it has not said.
fn computer(id: &str, offers: impl Into<Option<bool>>) -> Computer {
    let case = json!({
        "capabilities": {"source": offers.into().map_or(json!("not said"), Value::from)},
        "faults": [{"on": "source", "do": "disconnect", "times": u64::MAX}],
    });
    Computer {
        peer: MovePeer {
            engine_id: id.to_owned(),
            name: format!("Computer {id}"),
        },
        name: format!("Computer {id}"),
        listed: format!("Computer {id}"),
        machine: Arc::new(Rig::new(&Value::Null, &case).source),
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
    Held::shown(
        Sheet::new("p", "Mac Studio", "Claude Code", &names),
        "Agent",
    )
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
    assert!(held.press(Act::Close));
    let mut running = self::held();
    ready(&mut running);
    running.sheet.begin();
    assert!(!running.press(Act::Close));
    assert!(!running.shown);
    assert!(!running.press(Act::Reopen));
    assert!(running.shown);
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
    held.press(Act::Push);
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
    assert!(!held.press(Act::Back));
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

/// The sheet of a move to `e1`, which waits for the person.
fn waiting() -> Held {
    let mut held = held();
    ready(&mut held);
    named(&mut held);
    held.sheet.begin();
    paused(&mut held);
    held
}

#[test]
fn a_paused_sheet_always_closes_and_cancels_nothing() {
    for act in [Act::Close, Act::Cancel] {
        let (mover, told, engines) = mover_in(json!({}));
        let mut held = waiting();
        held.mover = Some(mover);
        assert!(held.press(act));
        // Its thread ends when every call it was asked for is over, and only then the channel closes.
        drop(held);
        let last = told.recv_timeout(Duration::from_secs(20));
        assert_eq!(last, Err(RecvTimeoutError::Disconnected), "{act:?}");
        let asked = locked(&engines.log);
        let asked: Vec<&str> = asked.iter().map(|entry| entry.call.as_str()).collect();
        assert!(asked.is_empty(), "{act:?} sent {asked:?}");
    }
}

/// The computers of the window once `e1` left it.
fn without_e1() -> Computers {
    Computers {
        others: vec![computer("e2", true)],
        ..computers()
    }
}

#[test]
fn a_paused_sheet_says_what_stays_open_when_an_end_does_not_answer_or_left_the_window() {
    let (all, away) = (computers(), without_e1());
    let mut state = banner_state("source", "committed", "e1");
    let pause = waiting().paused_lines(&state, &all);
    assert_eq!(pause.len(), 1, "both ends are there: {pause:?}");

    let mut held = waiting();
    assert!(!held.engine_changed("e1"));
    paused(&mut held);
    // Nobody can say that the other computer did not start the session.
    let gone = held.paused_lines(&state, &away);
    assert_eq!(gone.len(), 1, "{gone:?}");
    assert!(gone[0].contains("stays open on Computer e0"), "{gone:?}");

    state.apply(Event::Disconnected("lost".into()));
    let silent = waiting().paused_lines(&state, &all);
    assert_eq!(silent[..1], pause[..]);
    assert!(silent[1].starts_with("Computer e0 is not answering."));
    assert_eq!(held.paused_lines(&state, &away), silent[1..]);
    let mut running = waiting();
    running.sheet.begin();
    assert!(running.paused_lines(&state, &all).is_empty());
}

#[test]
fn a_pause_with_nobody_to_ask_offers_what_the_vector_says() {
    for case in crate::testing::vector("move")["alone"]["pauses"]
        .as_array()
        .unwrap()
    {
        let mut held = waiting();
        held.engine_changed("e1");
        let pause = match case["at"].as_str().unwrap() {
            "copying" => Pause::Copying,
            "nowhere" => Pause::Nowhere,
            "cannot_finish" => Pause::CannotFinish,
            "too_soon" => Pause::TooSoon,
            "cancelling" => Pause::Cancelling,
            "cancelling_here" => Pause::CancellingHere {
                committed: case["committed"].as_bool().unwrap_or(false),
            },
            "committing" => Pause::Committing,
            other => panic!("unknown pause {other}"),
        };
        ends(&mut held, Outcome::Paused(pause));
        assert_offers(offered(&held), case);
    }
}

#[test]
fn a_release_with_nobody_to_ask_is_done_at_the_second_press() {
    let state = record_of("e1");
    let (all, away) = (computers(), without_e1());
    assert!(Held::releasing(&state, &all, "p", |_| {}).is_none());
    let mut held = Held::releasing(&state, &away, "p", |_| {}).unwrap();
    let question = &crate::testing::vector("move")["alone"]["question"];
    let sought = question["text"].as_str().unwrap();
    let sought = sought.replace(question["machine"].as_str().unwrap(), "Computer e1");
    let sought = sought.replace(question["source"].as_str().unwrap(), "Computer e0");
    assert_eq!(held.release_question(&away), Some(sought));
    assert!(!held.press(Act::Decide(Action::Force)));
    assert_eq!(held.release_question(&away), None);
    assert!(matches!(held.sheet.stage, Stage::Moving { .. }));

    // Refused because the lease runs, it says when, and it asks again before the next one.
    ends(&mut held, Outcome::Paused(Pause::TooSoon));
    assert!(held.paused_lines(&state, &away)[0].contains("You can do it in 5m."));
    let answer = Err(Box::new(refused("no_space")));
    assert!(!held.told(Update::Checked { index: 0, answer }));
    assert!(held.paused_lines(&state, &away)[0].contains("You can do it in 5m."));
    assert!(!held.press(Act::Decide(Action::Force)));
    assert!(held.release_question(&away).is_some());
    assert!(held.is_paused(), "nothing was sent");
    assert!(held.press(Act::Close), "and any other answer ends it");

    // With the computer in the window the force is what it was: one press, and its own words.
    let mut held = waiting();
    ends(&mut held, Outcome::Paused(Pause::TooSoon));
    assert!(held.paused_lines(&state, &all)[0].contains("in a few minutes"));
    held.press(Act::Decide(Action::Force));
    assert_eq!(held.release_question(&all), None);
    assert!(matches!(held.sheet.stage, Stage::Moving { .. }));
}

#[test]
fn the_sheet_calls_the_source_what_the_window_calls_it() {
    let (free, all) = (state_with("agent", Value::Null, json!([])), computers());
    let opened = Held::open(&free, &all, "p", |_| {}).unwrap();
    assert_eq!(opened.sheet.source, "Computer e0");
    let state = banner_state("source", "prepared", "e1");
    let over = Held::over_unfinished(&state, &all, ("m1", Action::CancelMove), |_| {}).unwrap();
    assert_eq!(over.sheet.source, "Computer e0");
}

#[test]
fn a_move_that_did_not_commit_is_cancelled_with_nobody_to_ask() {
    let away = without_e1();
    let over = |state: &str, action| {
        let state = banner_state("source", state, "e1");
        Held::over_unfinished(&state, &away, ("m1", action), |_| {})
    };
    let held = over("prepared", Action::CancelMove).unwrap();
    assert!(matches!(held.sheet.stage, Stage::Moving { .. }));
    assert!(held.end_gone());
    assert!(over("prepared", Action::Finish).is_none());
    assert!(over("committing", Action::CancelMove).is_some());
    assert!(over("committing", Action::Finish).is_none());
}

#[test]
fn a_computer_that_leaves_the_window_is_asked_to_cancel_once_more() {
    let start = json!({"start": {"source": "prepared", "target": "arrived"}});
    let (mover, told, engines) = mover_in(start);
    let mut held = waiting();
    held.sheet.move_id = engines.scenario["moveId"].as_str().map(str::to_owned);
    paused(&mut held);
    held.mover = Some(mover);
    assert!(!held.engine_changed("e1"));
    // Its handle is dropped, so the channel closes when the cancel is over.
    drop(held);
    while told.recv_timeout(Duration::from_secs(20)).is_ok() {}
    let asked = locked(&engines.log);
    let asked: Vec<&str> = asked.iter().map(|entry| entry.call.as_str()).collect();
    assert!(asked.contains(&"target move.cancel"), "{asked:?}");
}

#[test]
fn a_hidden_sheet_has_a_chip_on_its_pane_before_the_engine_tells_a_phase() {
    let mut held = held();
    ready(&mut held);
    held.sheet.begin();
    assert_eq!(held.chip("p"), None, "the sheet is on screen");
    held.press(Act::Close);
    assert_eq!(held.chip("p").as_deref(), Some(MOVE_TITLE));
    assert_eq!(held.chip("q"), None);
    held.sheet.apply(Update::Report {
        index: 0,
        report: crate::r#move::Report::Phase(soyeht_protocol::MovePhase::Packing),
    });
    assert_eq!(held.chip("p"), held.sheet.progress());
}

#[test]
fn the_header_chip_prefers_the_carriers_live_progress_over_the_panes_phrase() {
    let state = state_with(
        "agent",
        json!({"moveId": "m1", "state": "prepared", "peer": peer("e1")}),
        json!([]),
    );
    assert_eq!(state.move_chip("p").as_deref(), Some(""));
    let mut held = held();
    ready(&mut held);
    held.sheet.begin();
    held.press(Act::Close);
    held.sheet.apply(Update::Report {
        index: 0,
        report: crate::r#move::Report::Phase(soyeht_protocol::MovePhase::Sending),
    });
    held.sheet.apply(Update::Report {
        index: 0,
        report: crate::r#move::Report::Sent {
            done: 12_000_000,
            total: 40_000_000,
        },
    });
    assert_eq!(
        chip_text(&state, Some(&held), "p").as_deref(),
        Some("Sending 12 of 40 MB")
    );
    held.sheet.apply(Update::Report {
        index: 0,
        report: crate::r#move::Report::Phase(soyeht_protocol::MovePhase::Unpacking),
    });
    assert_eq!(
        chip_text(&state, Some(&held), "p").as_deref(),
        Some("Setting it up on Computer e1")
    );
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
    assert_eq!(offered(&held), [Action::Force]);

    // "Try again" is for the engines as they are: the person opens the sheet again.
    let mut held = began();
    assert!(!held.engine_changed("e1"));
    let cancelled = Outcome::Stopped {
        cause: Cause::Cancelled,
        try_again: true,
    };
    assert!(!ends(&mut held, cancelled));
    assert!(held.press(Act::Back));
}

#[test]
fn a_computer_that_is_no_end_of_the_move_changes_its_engine_and_the_move_keeps_its_choices() {
    let began = || {
        let mut held = Held::shown(
            Sheet::new("p", "Mac Studio", "Claude Code", &computers().names()),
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
    assert!(!held.press(Act::StopAndMove));
    assert!(matches!(held.sheet.stage, Stage::Moving { .. }));
    // "Try again" would ask the engine that is there now by the name of the one that is gone.
    let mut held = began();
    ends(&mut held, refused("no_space"));
    assert!(held.press(Act::Back));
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

/// The source ends a move alone, so one whose other computer is not in the window is lost with the
/// machine too.
#[test]
fn an_open_move_counts_before_its_machine_goes_whether_or_not_the_other_end_is_here() {
    for (side, other, counts) in [
        ("source", "e1", true),
        ("source", "e9", true),
        ("target", "e1", false),
    ] {
        let open = json!([{"moveId": "m", "side": side, "state": "prepared", "paneId": "p",
            "peer": peer(other)}]);
        let state = state_with("agent", Value::Null, open);
        assert_eq!(
            computers().hold_an_open_move(&state),
            counts,
            "{side} {other}"
        );
    }
}

#[test]
fn with_nobody_to_ask_the_carrier_asks_the_source_alone() {
    let mut scenario = crate::testing::vector("move")["carrier"]["scenario"].clone();
    scenario["moveId"] = json!("m1");
    // The lease of the source has ended.
    scenario["leaseMs"] = json!(0);
    let rig = Rig::new(&scenario, &json!({"start": {"source": "committed"}}));
    let mut away = without_e1();
    away.source.as_mut().unwrap().machine = Arc::new(rig.source);
    let (tell, told) = std::sync::mpsc::channel();
    let deliver = move |update| tell.send(update).unwrap();
    let mut held = Held::releasing(&record_of("e1"), &away, "p", deliver).unwrap();
    let ended = || loop {
        // The other end never answers, so a carrier that asked it would not end here.
        if let Update::Ended { outcome, .. } = told.recv_timeout(Duration::from_secs(10)).unwrap() {
            return outcome;
        }
    };
    held.press(Act::Decide(Action::CancelMove));
    let outcome = ended();
    assert_eq!(outcome, Outcome::Paused(Pause::Nowhere));
    ends(&mut held, outcome);
    held.press(Act::Decide(Action::Force));
    held.press(Act::Decide(Action::Force));
    let forced = Outcome::Stopped {
        cause: Cause::Forced,
        try_again: false,
    };
    assert_eq!(ended(), forced);
    let sent = locked(&rig.world.sent);
    let releases: Vec<_> = sent
        .iter()
        .filter(|(label, _)| label == "source move.cancel")
        .map(|(_, params)| &params["force"])
        .collect();
    assert_eq!(releases, [&json!(true)]);
}

#[test]
fn a_failed_forced_release_offers_force_again_whether_or_not_peer_is_in_window() {
    let mut away = Held::releasing(&record_of("e1"), &without_e1(), "p", |_| {}).unwrap();
    assert!(!away.press(Act::Decide(Action::Force)));
    ends(
        &mut away,
        Outcome::Paused(Pause::CancellingHere { committed: true }),
    );
    assert_eq!(offered(&away), [Action::Force]);

    let mut present = waiting();
    ends(
        &mut present,
        Outcome::Paused(Pause::CancellingHere { committed: true }),
    );
    assert_eq!(offered(&present), [Action::Force]);
}

#[test]
fn a_closed_paused_sheet_remembers_its_choice_for_reopening_from_the_banner() {
    let mut state = banner_state("source", "prepared", "e1");
    let mut held = held();
    ready(&mut held);
    named(&mut held);
    held.sheet.begin();
    ends(&mut held, Outcome::Paused(Pause::Copying));
    let (move_id, choice) = held.paused_choice().unwrap();
    assert_eq!(move_id, "m1");
    assert_eq!(choice.workspace_id, "one");
    assert!(choice.trust_worktree);
    state.remember_move_choice(&move_id, choice.clone());
    let reopened =
        Held::over_unfinished(&state, &computers(), ("m1", Action::Finish), |_| {}).unwrap();
    assert_eq!(reopened.sheet.active_choice(), Some(choice));
}

#[test]
fn bring_it_back_from_record_seeds_committed_for_source_pause() {
    let mut scenario = vector("move")["carrier"]["scenario"].clone();
    scenario["moveId"] = json!("m1");
    let case = json!({"start": {"source": "committed", "target": "arrived"},
        "faults": [{"on": "source move.status", "do": "fail", "times": 1}]});
    let mut all = computers();
    all.source.as_mut().unwrap().machine = Arc::new(Rig::new(&scenario, &case).source);
    let (tell, told) = std::sync::mpsc::channel();
    let _held = Held::bringing_back(&record_of("e1"), &all, "p", move |u| _ = tell.send(u));
    let outcome = Outcome::Paused(Pause::CancellingHere { committed: true });
    let update = told.recv_timeout(Duration::from_secs(10)).unwrap();
    assert_eq!(update, Update::Ended { index: 0, outcome });
}
