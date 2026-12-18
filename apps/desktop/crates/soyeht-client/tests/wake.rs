//! What the client does when its system wakes or its network path changes (contract 22,
//! section 8): the `wake` rule of `contracts/vectors/reconnect.json`.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use serde_json::json;
use soyeht_client::{Engine, Event};
use soyeht_protocol::{client_policy, method};
use std::time::{Duration, Instant};

#[path = "support/fake_engine.rs"]
mod fake_engine;
use fake_engine::{FakeEngine, accept_connected, listen, next, socket_path, wait_for};

fn rule() -> serde_json::Value {
    let file = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../../contracts/vectors/reconnect.json"),
    )
    .unwrap();
    serde_json::from_str::<serde_json::Value>(&file).unwrap()["wake"].clone()
}

#[test]
fn the_rule_is_the_policys_probe_and_the_waits_start_over() {
    let rule = rule();
    assert_eq!(rule["live"]["probe"], method::ENGINE_STATUS);
    assert_eq!(
        rule["live"]["probeDeadlineMs"],
        client_policy::MACHINE_PROBE_MS
    );
    assert_eq!(rule["live"]["unanswered"]["dialAfterMs"], 0);
    assert_eq!(rule["waiting"]["dialAfterMs"], 0);
    // The waits after a wake are the first waits of any connection.
    let first: Vec<_> = rule["waiting"]["waitsAfterMs"].as_array().unwrap().clone();
    assert_eq!(first, [json!(1000), json!(2000), json!(4000)]);
}

#[test]
fn a_live_route_that_answers_the_probe_is_left_alone() {
    let (listener, path) = listen("wake-answered");
    let (engine, inbox) = Engine::start(path);
    let mut remote = accept_connected(&listener, &inbox);

    engine.wake();
    let probe = remote.expect(method::ENGINE_STATUS);
    remote.reply(&probe, json!({}));
    // Nothing ended: no disconnection comes, and the engine can still be spoken to.
    std::thread::sleep(Duration::from_millis(600));
    assert!(inbox.try_recv().is_err(), "a route that answered was ended");
    engine.stop();
}

#[test]
fn a_live_route_that_does_not_answer_is_ended_and_dialled_at_once() {
    let (listener, path) = listen("wake-silent");
    let (engine, inbox) = Engine::start(path);
    let mut remote = accept_connected(&listener, &inbox);

    let woke = Instant::now();
    engine.wake();
    remote.expect(method::ENGINE_STATUS);
    wait_for(&inbox, |event| matches!(event, Event::Disconnected(_)));
    let deadline = Duration::from_millis(client_policy::MACHINE_PROBE_MS);
    assert!(woke.elapsed() >= deadline, "ended before the probe's time");
    // The next dial is at once, not after the first wait of a timer (a second).
    let ended = Instant::now();
    let mut again = FakeEngine::accept(&listener);
    assert!(ended.elapsed() < Duration::from_millis(600));
    again.complete(&inbox);
    engine.stop();
}

#[test]
fn a_route_that_waits_is_dialled_at_once_and_its_waits_start_over() {
    // Nothing listens: each try fails, and the waits double.
    let path = socket_path("wake-waiting");
    let _ = std::fs::remove_file(&path);
    let (engine, inbox) = Engine::start(path);
    let started = Instant::now();
    assert!(matches!(next(&inbox), Event::Disconnected(_)));
    assert!(matches!(next(&inbox), Event::Disconnected(_)));
    // The wait now is two seconds. A wake dials at once.
    let waited = started.elapsed();
    engine.wake();
    assert!(matches!(next(&inbox), Event::Disconnected(_)));
    assert!(started.elapsed() < waited + Duration::from_millis(600));
    // And the wait after it is the first again, not the four seconds the doubling reached.
    let third = Instant::now();
    assert!(matches!(next(&inbox), Event::Disconnected(_)));
    assert!(
        third.elapsed() < Duration::from_millis(1800),
        "{:?}",
        third.elapsed()
    );
    engine.stop();
}

#[test]
fn a_request_to_dial_while_connected_does_not_cut_the_next_wait_short() {
    let (listener, path) = listen("wake-stale");
    let (engine, inbox) = Engine::start(path);
    let remote = accept_connected(&listener, &inbox);
    // Nothing is waiting: neither request means anything to a live route.
    engine.try_again();
    drop(remote);
    wait_for(&inbox, |event| matches!(event, Event::Disconnected(_)));
    let ended = Instant::now();
    let _again = FakeEngine::accept(&listener);
    assert!(
        ended.elapsed() >= Duration::from_millis(800),
        "dialled at once: {:?}",
        ended.elapsed()
    );
    engine.stop();
}
