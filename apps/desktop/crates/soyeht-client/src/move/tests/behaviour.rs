//! What the vector cannot say: how many parts are in flight, what the person is told while it
//! runs, what each request carries, and the inbox a connection feeds.

use super::{
    script::{Clock, Rig, locked},
    vector::{act, with_carrier},
};
use crate::{
    r#move::{Carrier, Cause, Checked, Control, Decision, End, Inbox, Outcome, Report},
    testing::vector,
};
use serde_json::{Value, json};
use soyeht_protocol::{
    EventName, MovePeer, MovePhase,
    client_policy::{MOVE_PART_RETRIES, MOVE_PARTS_IN_FLIGHT, RECONNECT_DELAY_MS},
};
use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
        mpsc,
    },
    time::Duration,
};

fn scenario() -> Value {
    vector("move")["carrier"]["scenario"].clone()
}

fn rig(case: Value) -> (Rig, Value) {
    let scenario = scenario();
    (Rig::new(&scenario, &case), scenario)
}

fn sent(rig: &Rig, label: &str) -> Vec<Value> {
    locked(&rig.world.sent)
        .iter()
        .filter(|(sent, _)| sent == label)
        .map(|(_, params)| params.clone())
        .collect()
}

#[test]
fn no_more_parts_are_in_flight_than_the_policy_allows_and_that_many_are() {
    let (rig, scenario) = rig(json!({}));
    *locked(&rig.world.read_takes) = Duration::from_millis(40);
    let outcome = with_carrier(&rig, |carrier| act(carrier, &rig, &scenario, "run"));
    assert_eq!(outcome["kind"], "moved");
    assert_eq!(
        rig.world.most_in_flight.load(Ordering::SeqCst),
        usize::try_from(MOVE_PARTS_IN_FLIGHT).unwrap()
    );
}

#[test]
fn a_part_is_tried_again_as_often_as_the_policy_allows_and_no_more() {
    let case = json!({"faults": [
        {"on": "target move.part.put transcript 0", "do": "disconnect", "times": 99},
    ]});
    let (rig, scenario) = rig(case);
    let outcome = with_carrier(&rig, |carrier| act(carrier, &rig, &scenario, "run"));
    assert_eq!(outcome["at"], "copying");
    let tries = locked(&rig.world.log)
        .iter()
        .filter(|entry| entry.call == "target move.part.put transcript 0")
        .count();
    assert_eq!(tries as u64, MOVE_PART_RETRIES + 1);
    // Between them it left the connection the time to come back.
    assert!(rig.world.clock.load(Ordering::SeqCst) >= 3 * RECONNECT_DELAY_MS);
}

#[test]
fn each_end_is_told_who_the_other_is_and_what_the_person_chose() {
    let (rig, scenario) = rig(json!({}));
    with_carrier(&rig, |carrier| act(carrier, &rig, &scenario, "run"));
    let peer =
        |params: &Value| -> MovePeer { serde_json::from_value(params["peer"].clone()).unwrap() };
    assert_eq!(peer(&sent(&rig, "source move.prepare")[0]).name, "server");
    assert_eq!(peer(&sent(&rig, "target move.receive")[0]).name, "laptop");
    let materialize = &sent(&rig, "target move.materialize")[0];
    assert_eq!(materialize["trustWorktree"], true);
    let start = &sent(&rig, "target move.start")[0];
    assert_eq!(start["commitSeq"], "7");
    assert_eq!(start["continue"], true);
    // The manifest the target gets is the one the source made.
    let received = &sent(&rig, "target move.receive")[0];
    assert_eq!(received["manifest"]["moveId"], "move-1");
    assert_eq!(received["workspaceId"], "workspace-target");
}

#[test]
fn a_step_that_is_sent_again_carries_the_same_key() {
    let case = json!({"faults": [{"on": "source move.commit", "do": "disconnect", "times": 2}]});
    let (rig, scenario) = rig(case);
    with_carrier(&rig, |carrier| act(carrier, &rig, &scenario, "run"));
    let keys: Vec<Value> = sent(&rig, "source move.commit")
        .iter()
        .map(|params| params["idempotencyKey"].clone())
        .collect();
    assert_eq!(keys.len(), 3);
    assert!(
        keys.iter().all(|key| *key == json!("move-1.commit")),
        "{keys:?}"
    );
}

/// Runs `test` with a carrier between the rig's engines, and returns what it said to the person.
fn told_by<T>(rig: &Rig, test: impl FnOnce(&Carrier<'_>) -> T) -> (T, Vec<Report>) {
    let told: Mutex<Vec<Report>> = Mutex::new(Vec::new());
    let outcome = {
        let report = |_: &Control, report: Report| locked(&told).push(report);
        let clock = Clock(Arc::clone(&rig.world));
        test(&super::vector::carrier_of(rig, &clock, &report))
    };
    let said = locked(&told).clone();
    (outcome, said)
}

#[test]
fn the_parts_in_flight_tell_as_the_call_they_belong_to_and_are_not_heard_once_it_is_replaced() {
    let (rig, scenario) = rig(json!({}));
    *locked(&rig.world.read_takes) = Duration::from_millis(300);
    let current = AtomicU64::new(1);
    let told: Mutex<Vec<Report>> = Mutex::new(Vec::new());
    // Every report with the number of the call that made it, whether the window hears it or not.
    let made: Mutex<Vec<(Option<u64>, Report)>> = Mutex::new(Vec::new());
    // What the window hears: a report of a call that is not the person's now is dropped.
    let report = |control: &Control, report: Report| {
        locked(&made).push((control.number(), report.clone()));
        if control.number() == Some(current.load(Ordering::SeqCst)) {
            locked(&told).push(report);
        }
    };
    let clock = Clock(Arc::clone(&rig.world));
    let carrier = super::vector::carrier_of(&rig, &clock, &report);
    let choice = super::vector::choice_of(&scenario);
    std::thread::scope(|scope| {
        scope.spawn(|| carrier.run(&Control::numbered(1), &choice));
        // The first call is sending, with parts in flight, when a second one takes its place.
        while !locked(&told).contains(&Report::Phase(MovePhase::Sending)) {
            std::thread::sleep(Duration::from_millis(5));
        }
        current.store(2, Ordering::SeqCst);
    });
    let sent = locked(&told)
        .iter()
        .filter(|report| matches!(report, Report::Sent { .. }))
        .count();
    assert_eq!(sent, 0, "the bytes of a replaced call reached the window");
    // The parts were told, and as the call that sent them: without that the check above is empty.
    assert!(
        locked(&made)
            .iter()
            .any(|(number, report)| *number == Some(1) && matches!(report, Report::Sent { .. })),
        "no part was told as the first call"
    );
}

#[test]
fn the_person_is_told_each_phase_the_bytes_and_an_engine_that_does_not_answer() {
    let case = json!({"faults": [{"on": "source move.commit", "do": "disconnect", "times": 1}]});
    let (rig, scenario) = rig(case);
    let choice = super::vector::choice_of(&scenario);
    let (_, told) = told_by(&rig, |carrier| carrier.run(&Control::default(), &choice));
    let phases: Vec<MovePhase> = told
        .iter()
        .filter_map(|report| match report {
            Report::Phase(phase) => Some(phase.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(
        phases,
        [
            MovePhase::Packing,
            MovePhase::Sending,
            MovePhase::Unpacking,
            MovePhase::Starting
        ]
    );
    let last_sent = told.iter().rev().find_map(|report| match report {
        Report::Sent { done, total } => Some((*done, *total)),
        _ => None,
    });
    assert_eq!(last_sent.map(|(done, total)| done >= total), Some(true));
    assert!(told.contains(&Report::Unreachable(crate::r#move::End::Source)));
    assert!(told.contains(&Report::Reached(crate::r#move::End::Source)));
}

#[test]
fn the_person_is_told_what_a_cancel_waits_for_and_when_it_is_over() {
    let case = json!({
        "start": {"source": "committing", "target": "arrived"},
        "faults": [{"on": "source move.cancel", "do": "busy", "times": 2}],
    });
    let (rig, scenario) = rig(case);
    let (outcome, told) = told_by(&rig, |carrier| {
        super::vector::act(carrier, &rig, &scenario, "cancel")
    });
    assert_eq!(outcome["kind"], "stopped");
    let waits = told
        .iter()
        .filter(|report| **report == Report::Waiting(crate::r#move::End::Source))
        .count();
    assert_eq!(waits, 2, "said at each busy answer: {told:?}");
    assert_eq!(
        told.last(),
        Some(&Report::Reached(crate::r#move::End::Source))
    );
}

#[test]
fn the_inbox_keeps_the_updates_of_each_move_in_order_and_the_manifest_of_a_prepared_one() {
    let inbox = Inbox::default();
    let event = |move_id: &str, state: &str| json!({"eventId": "1", "at": "t", "moveId": move_id, "side": "source", "state": state});
    inbox.accept(EventName::MoveUpdated, &event("a", "preparing"));
    inbox.accept(EventName::MoveUpdated, &event("b", "preparing"));
    inbox.accept(EventName::MoveUpdated, &event("a", "prepared"));
    // Another event, and one this build cannot read, are not kept.
    inbox.accept(EventName::MoveProgress, &event("a", "released"));
    inbox.accept(EventName::MoveUpdated, &json!({"moveId": "a"}));
    let states: Vec<_> = std::iter::from_fn(|| inbox.next("a", Duration::ZERO))
        .map(|update| update.state)
        .collect();
    assert_eq!(
        states,
        [
            soyeht_protocol::MoveState::Preparing,
            soyeht_protocol::MoveState::Prepared
        ]
    );
    assert!(inbox.next("a", Duration::ZERO).is_none());
    assert!(inbox.next("b", Duration::ZERO).is_some());
    assert!(inbox.manifest("a").is_none());
}

#[test]
fn the_inbox_drops_the_oldest_updates_past_what_it_holds() {
    let inbox = Inbox::default();
    for sequence in 0..100 {
        inbox.accept(
            EventName::MoveUpdated,
            &json!({"eventId": sequence.to_string(), "at": "t", "moveId": "a", "side": "source", "state": "preparing"}),
        );
    }
    let held = std::iter::from_fn(|| inbox.next("a", Duration::ZERO)).count();
    assert!(held < 100 && held > 0);
}

#[test]
fn a_move_whose_parts_were_all_copied_goes_straight_to_the_arrival() {
    let case = json!({"start": {"source": "prepared", "target": "receiving", "held": ["git 0", "git 1", "git 2", "transcript 0"]}});
    let (rig, scenario) = rig(case);
    let outcome = with_carrier(&rig, |carrier| act(carrier, &rig, &scenario, "finish"));
    assert_eq!(outcome["kind"], "moved");
    let log = locked(&rig.world.log);
    assert!(!log.iter().any(|entry| entry.call.contains("move.part")));
}

#[test]
fn a_force_made_while_the_run_is_starting_the_target_stops_the_run_and_the_target_never_starts() {
    // The target does not answer the start, and says nothing of the move when asked.
    let case = json!({"faults": [
        {"on": "target move.start", "do": "disconnect", "times": 2},
        {"on": "target move.status", "do": "gone", "times": 99},
    ]});
    let (rig, scenario) = rig(case);
    let (asked, hear) = mpsc::channel::<()>();
    let (go, wait) = mpsc::channel::<()>();
    let wait = Mutex::new(wait);
    // The run is held where it first finds the target silent, so the force comes while it loops.
    let report = move |_: &Control, report: Report| {
        if report == Report::Unreachable(End::Target) {
            asked.send(()).unwrap();
            wait.lock().unwrap().recv().unwrap();
        }
    };
    let choice = super::vector::choice_of(&scenario);
    let clock = Clock(Arc::clone(&rig.world));
    let carrier = super::vector::carrier_of(&rig, &clock, &report);
    let (run, forced) = std::thread::scope(|scope| {
        let runner = scope.spawn(|| carrier.run(&Control::default(), &choice));
        hear.recv().unwrap();
        // The source's lease runs out, on its own clock.
        rig.world.clock.fetch_add(300_000, Ordering::SeqCst);
        let forced = carrier.finish(&Control::default(), "move-1", &choice, Decision::Force);
        go.send(()).unwrap();
        (runner.join().unwrap(), forced)
    });
    let stopped = Outcome::Stopped {
        cause: Cause::Forced,
        try_again: false,
    };
    assert_eq!(forced, stopped);
    assert_eq!(run, stopped);
    let log = locked(&rig.world.log);
    let starts = log.iter().filter(|entry| entry.call == "target move.start");
    assert_eq!(starts.count(), 1, "the run sent the start again");
    drop(log);
    assert_ne!(
        locked(&rig.target.state).state,
        Some(soyeht_protocol::MoveState::Started)
    );
    assert_eq!(
        locked(&rig.source.state).state,
        Some(soyeht_protocol::MoveState::Released)
    );
}

/// What the check of the pane says of a target that answers as `target` says.
fn checked_with(target: Value) -> Result<Checked, Box<Outcome>> {
    let (rig, scenario) = self::rig(json!({ "target": target }));
    with_carrier(&rig, |carrier| {
        carrier.check(scenario["paneId"].as_str().unwrap())
    })
}

#[test]
fn a_target_with_no_project_that_can_clone_is_not_the_end_of_the_check() {
    let checked =
        checked_with(json!({"refuse": "repository_not_found", "cloneable": true})).unwrap();
    assert!(!checked.target.ready);
    assert_eq!(checked.target.cloneable, Some(true));
    // Without the answer that it can clone, the same refusal ends the check, and so does a
    // refusal that is more than the missing project.
    assert!(checked_with(json!({"refuse": "repository_not_found"})).is_err());
    assert!(checked_with(json!({"refuse": "no_space", "cloneable": true})).is_err());
}

#[test]
fn an_engine_that_has_not_said_what_it_offers_is_asked_and_not_called_too_old() {
    let checked = |offers: Value| {
        let (rig, scenario) = self::rig(json!({"capabilities": {"target": offers}}));
        let pane = scenario["paneId"].as_str().unwrap();
        let answer = with_carrier(&rig, |carrier| carrier.check(pane));
        (answer.is_ok(), sent(&rig, "target move.target.check").len())
    };
    assert_eq!(checked(json!("not said")), (true, 1));
    assert_eq!(checked(json!(false)), (false, 0));
}

#[test]
fn a_move_that_clones_asks_for_the_clone_and_names_no_project() {
    let (rig, scenario) = self::rig(json!({}));
    let mut choice = super::vector::choice_of(&scenario);
    choice.clone_project = true;
    choice.workspace_id = String::new();
    let outcome = with_carrier(&rig, |carrier| {
        let control = Control::default();
        carrier.run(&control, &choice)
    });
    assert!(matches!(outcome, Outcome::Moved(_)), "{outcome:?}");
    let received = &sent(&rig, "target move.receive")[0];
    assert_eq!(received["clone"], true);
    assert!(received.get("workspaceId").is_none_or(Value::is_null));
}

#[test]
fn pushing_the_branch_asks_the_source_alone_and_says_why_it_did_not_work() {
    let (rig, scenario) = self::rig(json!({}));
    let pane = scenario["paneId"].as_str().unwrap();
    let pushed = with_carrier(&rig, |carrier| carrier.push(pane)).unwrap();
    assert_eq!(pushed.branch, "feat/x");
    assert_eq!(sent(&rig, "source move.push").len(), 1);
    assert!(sent(&rig, "target move.push").is_empty());
    let (rig, scenario) = self::rig(json!({"source": {"pushFails": true}}));
    let failed = with_carrier(&rig, |carrier| {
        carrier.push(scenario["paneId"].as_str().unwrap())
    })
    .unwrap_err();
    let Outcome::Refused(refused) = *failed else {
        panic!("{failed:?}");
    };
    assert_eq!(
        refused.findings[0].reason,
        soyeht_protocol::MoveRefusal::PushFailed
    );
}

#[test]
fn a_target_that_regresses_from_starting_to_arrived_retries_once_with_a_new_key_then_pauses() {
    struct RegressingTarget(Mutex<Vec<String>>);
    impl crate::r#move::Machine for RegressingTarget {
        fn call(&self, request: &soyeht_protocol::Request) -> crate::Result<Value> {
            match request {
                soyeht_protocol::Request::MoveStart(params) => {
                    locked(&self.0).push(params.idempotency_key.clone());
                    Ok(json!({"state": "starting"}))
                }
                soyeht_protocol::Request::MoveStatus(_) => Ok(json!({
                    "moves": [{"moveId": "move-1", "side": "target", "state": "arrived"}]
                })),
                _ => panic!("unexpected target call: {request:?}"),
            }
        }
        fn upload(
            &self,
            _: &soyeht_protocol::Request,
            _: &crate::attachments::Upload,
        ) -> crate::Result<Value> {
            unreachable!()
        }
        fn download(&self, _: &soyeht_protocol::Request) -> crate::Result<(Value, Vec<u8>)> {
            unreachable!()
        }
        fn capabilities(&self) -> Option<Vec<Value>> {
            Some(vec![json!("session-move")])
        }
        fn next_update(&self, _: &str, _: Duration) -> Option<soyeht_protocol::MoveUpdatedEvent> {
            None
        }
        fn prepared_manifest(&self, _: &str) -> Option<soyeht_protocol::MoveManifest> {
            None
        }
    }

    let (rig, scenario) = rig(json!({"start": {"source": "committed"}}));
    let target = RegressingTarget(Mutex::new(Vec::new()));
    let clock = Clock(Arc::clone(&rig.world));
    let report = |_: &Control, _: Report| {};
    let carrier = Carrier::new(
        crate::r#move::Party {
            machine: &rig.source,
            peer: MovePeer {
                engine_id: "e-source".into(),
                name: "laptop".into(),
            },
        },
        crate::r#move::Party {
            machine: &target,
            peer: MovePeer {
                engine_id: "e-target".into(),
                name: "server".into(),
            },
        },
        &clock,
        &report,
    );
    let choice = super::vector::choice_of(&scenario);
    let outcome = carrier.finish(&Control::default(), "move-1", &choice, Decision::Finish);
    assert_eq!(outcome, Outcome::Paused(crate::r#move::Pause::Nowhere));
    let keys = locked(&target.0);
    assert_eq!(keys.len(), 2, "expected one retry of move.start: {keys:?}");
    assert_ne!(keys[0], keys[1], "second start must use a new key");
}

fn finish_on_other_window(rig: &Rig, target: soyeht_protocol::MoveState) {
    let mut source = locked(&rig.source.state);
    source.state = Some(soyeht_protocol::MoveState::Committed);
    source.commit_seq = Some("7".to_owned());
    drop(source);
    locked(&rig.target.state).state = Some(target);
}

/// How `finish` of `case` ends when `other` acts on the engines at each report.
fn finished_beside(case: Value, other: impl Fn(&Rig, Report) + Sync) -> Value {
    let (rig, scenario) = rig(case);
    let clock = Clock(Arc::clone(&rig.world));
    let report = |_: &Control, report: Report| other(&rig, report);
    let carrier = super::vector::carrier_of(&rig, &clock, &report);
    act(&carrier, &rig, &scenario, "finish")
}

#[test]
fn waiting_for_unpack_or_pack_ends_moved_when_another_window_completes_the_move() {
    use soyeht_protocol::MoveState;
    for (start, wait_phase, target_state, cancel_on) in [
        (
            json!({"source": "prepared", "target": "materializing"}),
            MovePhase::Unpacking,
            MoveState::Started,
            "target move.status",
        ),
        (
            json!({"source": "prepared", "target": "materializing"}),
            MovePhase::Unpacking,
            MoveState::Starting,
            "target move.status",
        ),
        (
            json!({"source": "preparing"}),
            MovePhase::Packing,
            MoveState::Started,
            "source move.status",
        ),
    ] {
        let case = json!({
            "start": start,
            "person": {"cancelAfter": {"call": cancel_on, "count": 4}},
        });
        let outcome = finished_beside(case, |rig, report| {
            if report == Report::Phase(wait_phase.clone()) {
                finish_on_other_window(rig, target_state.clone());
            } else if report == Report::Phase(MovePhase::Starting) {
                locked(&rig.target.state).state = Some(MoveState::Started);
            }
        });
        assert_eq!(
            outcome["kind"], "moved",
            "{wait_phase:?} -> {target_state:?}"
        );
    }
}

#[test]
fn cancelling_after_another_window_started_the_target_ends_moved() {
    let case = json!({
        "start": {"source": "prepared", "target": "received"},
        "faults": [{"on": "target move.materialize", "do": "disconnect", "times": 1}],
        "person": {"cancelAfter": {"call": "target move.materialize", "count": 1}},
    });
    let outcome = finished_beside(case, |rig, report| {
        if report == Report::Unreachable(End::Target) {
            finish_on_other_window(rig, soyeht_protocol::MoveState::Started);
        }
    });
    assert_eq!(outcome["kind"], "moved");
}

#[test]
fn move_start_retries_while_target_is_busy_placing_the_session() {
    let case = json!({
        "start": {"source": "committed", "target": "arrived"},
        "faults": [{"on": "target move.start", "do": "busy", "times": 2}],
    });
    let (rig, scenario) = rig(case);
    let (outcome, told) = told_by(&rig, |carrier| act(carrier, &rig, &scenario, "finish"));
    assert_eq!(outcome["kind"], "moved");
    assert!(!told.contains(&Report::Unreachable(End::Target)));
    assert_eq!(sent(&rig, "target move.start").len(), 3);
}

#[test]
fn a_cancel_while_a_part_fails_ends_the_move_at_once() {
    for count in [1, MOVE_PART_RETRIES + 1] {
        let case = json!({
            "start": {
                "source": "prepared",
                "target": "receiving",
                "held": ["git 0", "git 1", "git 2"],
            },
            "faults": [
                {"on": "target move.part.put transcript 0", "do": "disconnect", "times": 99},
            ],
            "person": {"cancelAfter": {"call": "target move.part.put transcript 0", "count": count}},
        });
        let (rig, scenario) = rig(case);
        let outcome = with_carrier(&rig, |carrier| act(carrier, &rig, &scenario, "finish"));
        assert_eq!(outcome["kind"], "stopped", "count={count}: {outcome}");
        assert_eq!(outcome["cause"], "cancelled", "count={count}: {outcome}");
        assert_eq!(
            locked(&rig.target.state).state,
            Some(soyeht_protocol::MoveState::Cancelled),
            "count={count}"
        );
        if count == 1 {
            assert_eq!(rig.world.clock.load(Ordering::SeqCst), 0);
        }
    }
}

#[test]
fn concurrent_finish_during_copy_advances_instead_of_pausing_at_copying() {
    let case = json!({
        "start": {
            "source": "prepared",
            "target": "receiving",
            "held": ["git 0", "git 1", "git 2"],
        },
    });
    let (rig, scenario) = rig(case);
    let clock = Clock(Arc::clone(&rig.world));
    let report = |_: &Control, report: Report| {
        if report == Report::Phase(MovePhase::Sending) {
            locked(&rig.target.state).state = Some(soyeht_protocol::MoveState::Arrived);
        }
    };
    let carrier = super::vector::carrier_of(&rig, &clock, &report);
    let outcome = act(&carrier, &rig, &scenario, "finish");
    assert_eq!(outcome["kind"], "moved");
    let puts = locked(&rig.world.log)
        .iter()
        .filter(|entry| entry.call == "target move.part.put transcript 0")
        .count();
    assert_eq!(puts, 1);
}

#[test]
fn concurrent_finish_before_move_receive_advances_instead_of_cancelling() {
    for (case, on_sent) in [
        (
            json!({
                "start": {"source": "preparing"},
                "source": {"finishOnStatus": true},
            }),
            false,
        ),
        (
            json!({
                "start": {
                    "source": "prepared",
                    "target": "receiving",
                    "held": ["git 0", "git 1", "git 2"],
                },
            }),
            true,
        ),
    ] {
        let outcome = finished_beside(case, |rig, report| {
            let hit = if on_sent {
                matches!(report, Report::Sent { .. })
            } else {
                report == Report::Phase(MovePhase::Packing)
            };
            if hit {
                locked(&rig.target.state).state = Some(soyeht_protocol::MoveState::Arrived);
            }
        });
        assert_eq!(outcome["kind"], "moved", "on_sent={on_sent}: {outcome}");
    }
}

#[test]
fn cancelling_a_move_that_already_started_on_the_target_ends_moved() {
    for start in [
        json!({"source": "released", "target": "started"}),
        json!({"target": "started"}),
    ] {
        let (rig, scenario) = rig(json!({"start": start}));
        let outcome = with_carrier(&rig, |carrier| act(carrier, &rig, &scenario, "cancel"));
        assert_eq!(outcome["kind"], "moved", "{start}: {outcome}");
        assert_eq!(outcome["continuation"], "native", "{start}: {outcome}");
    }
}
