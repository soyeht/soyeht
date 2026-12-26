//! The cases of the `carrier` section of `contracts/vectors/move.json`, which the Swift carrier
//! passes as well: what the carrier sent to two scripted engines, in what order, and how it ended.

use super::script::{Clock, Rig, locked};
use crate::{
    r#move::{Carrier, Cause, Choice, Control, Decision, Outcome, Party, Pause},
    testing::vector,
};
use serde_json::{Value, json};
use soyeht_protocol::{MovePeer, MoveRefusal};
use std::{collections::BTreeMap, sync::Arc};

fn describe(outcome: &Outcome) -> Value {
    match outcome {
        Outcome::Moved(arrival) => {
            let mut moved = json!({"kind": "moved", "continuation": arrival.continuation});
            if let Some(reason) = &arrival.reason {
                moved["reason"] = json!(reason);
            }
            moved
        }
        Outcome::Refused(refused) => json!({
            "kind": "refused", "side": refused.side,
            // A reason this build does not know is the one word `unknown`, in both carriers.
            "reasons": refused.findings.iter().map(|finding| match finding.reason {
                MoveRefusal::Unknown => json!("unknown"),
                ref reason => json!(reason),
            }).collect::<Vec<_>>(),
        }),
        Outcome::Stopped { cause, try_again } => json!({
            "kind": "stopped", "tryAgain": try_again,
            "cause": match cause {
                Cause::ChangedSinceCapture => "changed_since_prepare",
                Cause::ArtifactHash => "artifact_hash",
                Cause::NotCommitted => "not_committed",
                Cause::Cancelled => "cancelled",
                Cause::Forced => "forced",
                Cause::Released(_) => "released",
                Cause::Failed(_) => "failed",
            },
        }),
        Outcome::Paused(Pause::CancellingHere { committed }) => json!({
            "kind": "paused",
            "at": "cancelling_here",
            "committed": committed,
        }),
        Outcome::Paused(pause) => json!({
            "kind": "paused",
            "at": match pause {
                Pause::Copying => "copying",
                Pause::Nowhere => "nowhere",
                Pause::CannotFinish => "cannot_finish",
                Pause::TooSoon => "too_soon",
                Pause::Cancelling => "cancelling",
                Pause::CancellingHere { .. } => unreachable!(),
                Pause::Committing => "committing",
            },
        }),
    }
}

fn peer(name: &str) -> MovePeer {
    MovePeer {
        engine_id: format!("engine-{name}"),
        name: name.to_owned(),
    }
}

pub fn choice_of(scenario: &Value) -> Choice {
    Choice {
        pane_id: scenario["paneId"].as_str().unwrap().to_owned(),
        workspace_id: scenario["workspaceId"].as_str().unwrap().to_owned(),
        clone_project: false,
        confirm_same_repository: false,
        trust_worktree: true,
        stop_turn: false,
        continue_work: true,
    }
}

/// Runs one action of a case and says how it ended.
pub fn act(carrier: &Carrier<'_>, rig: &Rig, scenario: &Value, action: &str) -> Value {
    act_with(carrier, rig, scenario, &choice_of(scenario), action)
}

fn act_with(
    carrier: &Carrier<'_>,
    rig: &Rig,
    scenario: &Value,
    choice: &Choice,
    action: &str,
) -> Value {
    if let Some(millis) = action.strip_prefix("wait:") {
        rig.world
            .clock
            .fetch_add(millis.parse().unwrap(), std::sync::atomic::Ordering::SeqCst);
        return json!({"kind": "waited"});
    }
    let id = scenario["moveId"].as_str().unwrap();
    // The person's hand on this call: each action has its own.
    let control = Arc::new(Control::default());
    *locked(&rig.world.control) = Arc::clone(&control);
    let outcome = match action {
        "check" => match carrier.check(&choice.pane_id) {
            Ok(_) => return json!({"kind": "checked"}),
            Err(outcome) => *outcome,
        },
        "run" => carrier.run(&control, choice),
        "finish" => carrier.finish(&control, id, choice, Decision::Finish),
        "cancel" => carrier.finish(&control, id, choice, Decision::Cancel),
        "force" => carrier.finish(&control, id, choice, Decision::Force),
        "cancelAlone" => carrier.finish(&control, id, choice, Decision::CancelAlone),
        "forceAlone" => carrier.finish(&control, id, choice, Decision::ForceAlone),
        other => panic!("unknown action {other}"),
    };
    describe(&outcome)
}

/// A carrier over the two engines of a rig, which a case keeps for all its actions: what it
/// learned of an engine that did not answer is what a forced release is judged by.
pub fn with_carrier<T>(rig: &Rig, test: impl FnOnce(&Carrier<'_>) -> T) -> T {
    let clock = Clock(Arc::clone(&rig.world));
    let report = |_: &crate::r#move::Control, _: crate::r#move::Report| {};
    test(&carrier_of(rig, &clock, &report))
}

/// A carrier over the two engines of a rig that tells `report` what it reports.
pub fn carrier_of<'a>(
    rig: &'a Rig,
    clock: &'a Clock,
    report: &'a (dyn Fn(&crate::r#move::Control, crate::r#move::Report) + Sync),
) -> Carrier<'a> {
    Carrier::new(
        Party {
            machine: &rig.source,
            peer: peer("laptop"),
        },
        Party {
            machine: &rig.target,
            peer: peer("server"),
        },
        clock,
        report,
    )
}

/// The log as a case says it: parts are one entry, and their calls are told apart.
fn calls_and_parts(rig: &Rig) -> (Vec<String>, BTreeMap<String, Vec<String>>) {
    let mut calls: Vec<String> = Vec::new();
    let mut parts: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut in_parts = false;
    for entry in locked(&rig.world.log).iter() {
        let words: Vec<&str> = entry.call.split(' ').collect();
        let is_part = matches!(words.get(1), Some(&"move.part.get" | &"move.part.put"));
        if !is_part {
            calls.push(entry.call.clone());
            in_parts = false;
            continue;
        }
        if !in_parts {
            calls.push("parts".to_owned());
            in_parts = true;
        }
        let step = format!(
            "{}{}",
            words[1].strip_prefix("move.part.").unwrap(),
            if entry.failed { "!" } else { "" }
        );
        parts
            .entry(format!("{} {}", words[2], words[3]))
            .or_default()
            .push(step);
    }
    (calls, parts)
}

fn state_of(engine: &super::script::Engine) -> Value {
    json!(locked(&engine.state).state)
}

fn strings(value: &Value) -> Vec<String> {
    value
        .as_array()
        .into_iter()
        .flatten()
        .map(|item| item.as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn the_carrier_does_what_the_vector_says_in_every_case() {
    let vector = vector("move");
    let scenario = &vector["carrier"]["scenario"];
    let cases = |section: &str| vector[section]["cases"].as_array().unwrap().iter();
    for case in cases("carrier").chain(cases("alone")) {
        let name = case["name"].as_str().unwrap();
        let rig = Rig::new(scenario, case);
        let actions = strings(&case["actions"]);
        let choice = if case["noChoice"].as_bool() == Some(true) {
            Choice {
                pane_id: scenario["paneId"].as_str().unwrap().to_owned(),
                ..Choice::default()
            }
        } else {
            choice_of(scenario)
        };
        let outcomes: Vec<Value> = with_carrier(&rig, |carrier| {
            actions
                .iter()
                .map(|action| act_with(carrier, &rig, scenario, &choice, action))
                .collect()
        });
        for (outcome, expected) in outcomes.iter().zip(case["outcomes"].as_array().unwrap()) {
            for (key, value) in expected.as_object().unwrap() {
                assert_eq!(&outcome[key], value, "{name}: {key} of {outcome}");
            }
        }
        let (calls, parts) = calls_and_parts(&rig);
        assert_eq!(calls, strings(&case["calls"]), "{name}: calls");
        let expected: BTreeMap<String, Vec<String>> = case["parts"]
            .as_object()
            .into_iter()
            .flatten()
            .map(|(part, steps)| (part.clone(), strings(steps)))
            .collect();
        if case["onlyTheseParts"].as_bool() == Some(true) {
            for (part, steps) in &expected {
                assert_eq!(parts.get(part), Some(steps), "{name}: part {part}");
            }
        } else {
            assert_eq!(parts, expected, "{name}: parts");
        }
        for (side, engine) in [("source", &rig.source), ("target", &rig.target)] {
            if let Some(state) = case["states"][side].as_str() {
                assert_eq!(state_of(engine), json!(state), "{name}: the {side}'s state");
            }
        }
        assert!(
            !*locked(&rig.world.started_early),
            "{name}: the target started before the commit"
        );
    }
}
