//! What the vector cannot say: how many parts are in flight, what the person is told while it
//! runs, what each request carries, and the inbox a connection feeds.

use super::{
    script::{Clock, Rig, locked},
    vector::{act, with_carrier},
};
use crate::{
    r#move::{Carrier, Cause, Control, Decision, End, Inbox, Outcome, Party, Report},
    testing::vector,
};
use serde_json::{Value, json};
use soyeht_protocol::{
    EventName, MovePeer, MovePhase,
    client_policy::{MOVE_PART_RETRIES, MOVE_PARTS_IN_FLIGHT},
};
use std::{
    sync::{Arc, Mutex, atomic::Ordering, mpsc},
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

#[test]
fn the_person_is_told_each_phase_the_bytes_and_an_engine_that_does_not_answer() {
    let case = json!({"faults": [{"on": "source move.commit", "do": "disconnect", "times": 1}]});
    let (rig, scenario) = rig(case);
    let told: Mutex<Vec<Report>> = Mutex::new(Vec::new());
    let report = |report: Report| locked(&told).push(report);
    let clock = Clock(Arc::clone(&rig.world));
    let carrier = Carrier::new(
        Party {
            machine: &rig.source,
            peer: MovePeer {
                engine_id: "a".into(),
                name: "a".into(),
            },
        },
        Party {
            machine: &rig.target,
            peer: MovePeer {
                engine_id: "b".into(),
                name: "b".into(),
            },
        },
        &clock,
        &report,
    );
    let choice = super::vector::choice_of(&scenario);
    carrier.run(&Control::default(), &choice);
    let told = locked(&told).clone();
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
            MovePhase::Stopping,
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
    let told: Mutex<Vec<Report>> = Mutex::new(Vec::new());
    let report = |report: Report| locked(&told).push(report);
    let clock = Clock(Arc::clone(&rig.world));
    let carrier = Carrier::new(
        Party {
            machine: &rig.source,
            peer: MovePeer {
                engine_id: "a".into(),
                name: "a".into(),
            },
        },
        Party {
            machine: &rig.target,
            peer: MovePeer {
                engine_id: "b".into(),
                name: "b".into(),
            },
        },
        &clock,
        &report,
    );
    let outcome = super::vector::act(&carrier, &rig, &scenario, "cancel");
    assert_eq!(outcome["kind"], "stopped");
    let told = locked(&told).clone();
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
    let report = move |report: Report| {
        if report == Report::Unreachable(End::Target) {
            asked.send(()).unwrap();
            wait.lock().unwrap().recv().unwrap();
        }
    };
    let clock = Clock(Arc::clone(&rig.world));
    let peer = |name: &str| MovePeer {
        engine_id: name.into(),
        name: name.into(),
    };
    let carrier = Carrier::new(
        Party {
            machine: &rig.source,
            peer: peer("a"),
        },
        Party {
            machine: &rig.target,
            peer: peer("b"),
        },
        &clock,
        &report,
    );
    let choice = super::vector::choice_of(&scenario);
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
