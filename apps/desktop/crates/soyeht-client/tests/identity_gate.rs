//! Which engine answered is checked before the client says a word to it (contract 22, section 3).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use soyeht_client::{
    Engine, Event,
    autostart::Autostart,
    machines::{Admission, Gate, Held},
};
use soyeht_protocol::frame::read_json;
use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

#[path = "support/fake_engine.rs"]
mod fake_engine;
use fake_engine::{FakeEngine, accept_connected, listen, next, wait_for};

/// A gate that admits the engine of the id it is given and holds any other as changed, and the
/// number of times it was asked.
fn gate(recorded: &Arc<Mutex<String>>) -> (Gate, Arc<AtomicUsize>) {
    let asked = Arc::new(AtomicUsize::new(0));
    let (recorded, counted) = (Arc::clone(recorded), Arc::clone(&asked));
    let gate: Gate = Arc::new(move |answered: &str| {
        counted.fetch_add(1, Ordering::SeqCst);
        let recorded = recorded.lock().unwrap().clone();
        if recorded == answered {
            Admission::Admit
        } else {
            Admission::Hold(Held::Changed {
                recorded,
                answered: answered.to_owned(),
            })
        }
    });
    (gate, asked)
}

#[test]
fn an_engine_with_another_id_is_told_nothing_and_not_dialled_until_the_person_confirms() {
    let (listener, path) = listen("gate-changed");
    let recorded = Arc::new(Mutex::new("old".to_owned()));
    let (gate, asked) = gate(&recorded);
    let (engine, inbox) = Engine::start_gated(path, Autostart::Off, None, Some(gate));

    let mut remote = FakeEngine::accept_as(&listener, "new");
    // The client closes without a `hello`, or anything else.
    assert!(
        read_json::<serde_json::Value>(&mut remote.0)
            .unwrap()
            .is_none()
    );
    let Event::Held(held) = wait_for(&inbox, |event| matches!(event, Event::Held(_))) else {
        unreachable!();
    };
    assert_eq!(
        held,
        Held::Changed {
            recorded: "old".into(),
            answered: "new".into()
        }
    );
    assert!(matches!(next(&inbox), Event::Disconnected(_)));
    // A held machine is not dialled again by a timer, whatever the wait.
    std::thread::sleep(Duration::from_millis(2200));
    assert_eq!(asked.load(Ordering::SeqCst), 1);

    // The person confirms the machine as it is now: the gate records it and the route is dialled.
    *recorded.lock().unwrap() = "new".to_owned();
    engine.try_again();
    let mut remote = FakeEngine::accept_as(&listener, "new");
    remote.handshake();
    wait_for(&inbox, |event| matches!(event, Event::Connected(_)));
    assert_eq!(asked.load(Ordering::SeqCst), 2);
    engine.stop();
}

#[test]
fn a_connection_the_set_holds_is_closed_and_waits_for_the_person() {
    let (listener, path) = listen("gate-hold");
    let recorded = Arc::new(Mutex::new("e1".to_owned()));
    let (gate, asked) = gate(&recorded);
    let (engine, inbox) = Engine::start_gated(path, Autostart::Off, None, Some(gate));
    let _remote = accept_connected(&listener, &inbox);

    engine.holder().hold(Held::SameEngine);
    wait_for(&inbox, |event| {
        matches!(event, Event::Held(Held::SameEngine))
    });
    assert!(matches!(next(&inbox), Event::Disconnected(_)));
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(asked.load(Ordering::SeqCst), 1, "a held engine was dialled");

    engine.try_again();
    let _remote = accept_connected(&listener, &inbox);
    engine.stop();
}
