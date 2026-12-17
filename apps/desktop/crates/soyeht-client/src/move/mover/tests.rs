use super::super::tests::{
    script::{Clock, Rig, locked},
    vector::choice_of,
};
use super::*;
use crate::{
    r#move::{Outcome, Report, Sheet, Stage},
    testing::vector,
};
use serde_json::{Value, json};
use soyeht_protocol::MovePeer;
use std::{sync::mpsc, time::Duration};

fn peer(name: &str) -> MovePeer {
    MovePeer {
        engine_id: format!("engine-{name}"),
        name: name.to_owned(),
    }
}

/// A mover over the scripted engines of the vector's first case, and what it tells.
fn mover(case: Value) -> (Mover, mpsc::Receiver<Update>, Value) {
    let scenario = vector("move")["carrier"]["scenario"].clone();
    let rig = Rig::new(&scenario, &case);
    let (tell, told) = mpsc::channel();
    let tell = std::sync::Mutex::new(tell);
    let mover = Mover::open_timed(
        Side {
            machine: Arc::new(rig.source),
            peer: peer("laptop"),
        },
        vec![Side {
            machine: Arc::new(rig.target),
            peer: peer("server"),
        }],
        Arc::new(Clock(Arc::clone(&rig.world))),
        move |update| {
            locked(&tell).send(update).unwrap_or_default();
        },
    );
    (mover, told, scenario)
}

fn next(told: &mpsc::Receiver<Update>) -> Update {
    told.recv_timeout(Duration::from_secs(20))
        .expect("an update")
}

#[test]
fn a_sheet_checks_the_computer_and_then_moves_the_session_to_it() {
    let (mover, told, scenario) = mover(json!({}));
    let choice = choice_of(&scenario);
    let mut sheet = Sheet::new(
        &choice.pane_id,
        "Claude Code",
        &[("engine-server".into(), "server".into())],
    );
    mover.check(&choice.pane_id);
    sheet.apply(next(&told));
    assert_eq!(
        sheet.chosen,
        Some(0),
        "the computer that is ready is the choice"
    );
    mover.run(0, choice);
    sheet.begin();
    loop {
        let update = next(&told);
        let ended = matches!(update, Update::Ended { .. });
        sheet.apply(update);
        if ended {
            break;
        }
    }
    assert!(matches!(
        sheet.stage,
        Stage::Ended(crate::r#move::Ended::Moved(_))
    ));
}

#[test]
fn a_run_tells_its_phases_before_it_ends() {
    let (mover, told, scenario) = mover(json!({}));
    mover.run(0, choice_of(&scenario));
    let mut phases = Vec::new();
    loop {
        match next(&told) {
            Update::Report {
                report: Report::Phase(phase),
                ..
            } => phases.push(phase),
            Update::Ended { outcome, .. } => {
                assert!(matches!(outcome, Outcome::Moved(_)), "{outcome:?}");
                break;
            }
            _ => {}
        }
    }
    assert!(
        phases.contains(&soyeht_protocol::MovePhase::Starting),
        "{phases:?}"
    );
}

#[test]
fn a_move_that_is_not_there_is_not_run() {
    let (mover, told, scenario) = mover(json!({}));
    mover.run(5, choice_of(&scenario));
    assert!(told.recv_timeout(Duration::from_millis(200)).is_err());
}
