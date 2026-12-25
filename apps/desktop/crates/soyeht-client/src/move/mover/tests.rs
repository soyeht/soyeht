use super::super::tests::{
    script::{Clock, Rig, World, locked},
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
    let (mover, told, world) = mover_in(case);
    (mover, told, world.scenario.clone())
}

/// [`mover`], with what its two engines share: their log says what was asked of them.
pub(in crate::r#move) fn mover_in(case: Value) -> (Mover, mpsc::Receiver<Update>, Arc<World>) {
    let scenario = vector("move")["carrier"]["scenario"].clone();
    let rig = Rig::new(&scenario, &case);
    let world = Arc::clone(&rig.world);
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
    (mover, told, world)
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
        "Mac Studio",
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

/// A run whose target never answers: `move.receive` is lost, over and over.
fn run_waiting_on_the_target() -> (Mover, mpsc::Receiver<Update>, Value) {
    mover(
        json!({"faults": [{"on": "target move.receive", "do": "disconnect", "times": 1_000_000}]}),
    )
}

/// Waits until the carrier says that the target does not answer.
fn until_silent(told: &mpsc::Receiver<Update>) {
    loop {
        if matches!(
            next(told),
            Update::Report {
                report: Report::Unreachable(_),
                ..
            }
        ) {
            return;
        }
    }
}

/// The end of the call that ends next, whatever else is told before it.
fn ended(told: &mpsc::Receiver<Update>) -> Outcome {
    loop {
        if let Update::Ended { outcome, .. } = next(told) {
            return outcome;
        }
    }
}

#[test]
fn a_cancel_reaches_a_run_that_waits_for_the_target() {
    let (mover, told, scenario) = run_waiting_on_the_target();
    mover.run(0, choice_of(&scenario));
    until_silent(&told);
    mover.cancel();
    assert!(
        matches!(
            ended(&told),
            Outcome::Stopped {
                cause: crate::r#move::Cause::Cancelled,
                ..
            }
        ),
        "the person's cancel ends the run that waits"
    );
}

#[test]
fn a_new_call_cancels_the_one_before_it_and_only_the_new_one_is_heard() {
    let (mover, told, scenario) = run_waiting_on_the_target();
    mover.run(0, choice_of(&scenario));
    until_silent(&told);
    // A second call takes the person's hand: the run before it is cancelled and ends without a
    // word to the window, and the person's cancel then reaches the second.
    mover.run(0, choice_of(&scenario));
    mover.cancel();
    // Dropping the mover ends its thread when every call is over, and then the channel closes: the
    // end of what the window will hear.
    drop(mover);
    let mut ends = 0;
    while let Ok(update) = told.recv_timeout(Duration::from_secs(20)) {
        ends += usize::from(matches!(update, Update::Ended { .. }));
    }
    assert!(
        matches!(told.try_recv(), Err(mpsc::TryRecvError::Disconnected)),
        "every call is over"
    );
    assert_eq!(ends, 1, "the call that was replaced does not end the sheet");
}

#[test]
fn a_call_that_is_replaced_while_it_tells_is_not_heard_after_the_new_one() {
    let calls = Calls::default();
    let (first, _) = calls.begin();
    let (begun, began) = mpsc::channel();
    let heard = std::sync::atomic::AtomicBool::new(false);
    std::thread::scope(|scope| {
        calls.deliver_if_current(Some(first), || {
            // A new call begins while the first one is telling: it waits for the telling to end.
            scope.spawn(|| {
                calls.begin();
                begun.send(()).unwrap();
            });
            assert!(began.recv_timeout(Duration::from_millis(200)).is_err());
            heard.store(true, std::sync::atomic::Ordering::SeqCst);
        });
    });
    assert!(heard.load(std::sync::atomic::Ordering::SeqCst));
    assert!(began.try_recv().is_ok());
    let mut told = false;
    calls.deliver_if_current(Some(first), || told = true);
    assert!(!told, "once a later call began, the first is not heard");
    calls.deliver_if_current(None, || told = true);
    assert!(told, "a thread that is not a call's is always heard");
}
