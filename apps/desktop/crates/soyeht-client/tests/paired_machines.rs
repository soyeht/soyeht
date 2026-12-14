//! A machine reached as a paired device, in a session with the local engine and an `ssh` machine
//! (contract 22, sections 3 and 5): which route wins when two reach one engine, and what removing
//! the machine does at the other end.
#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use soyeht_client::{
    Event,
    machines::{Held, MachineId, Removal, Route},
};
use soyeht_protocol::frame::read_json;
use std::time::Duration;

#[path = "support/fake_engine.rs"]
mod fake_engine;
#[path = "support/fake_ssh.rs"]
mod fake_ssh;
#[path = "support/paired_engine.rs"]
mod paired_engine;
#[path = "support/session.rs"]
mod session_support;
#[path = "support/mod.rs"]
mod support;
use fake_engine::{FakeEngine, wait_for};
use paired_engine::{DEVICE_ID, dead_credential, paired_engine};
use session_support::{Session, local_answers_as, session};

fn connected(session: &Session, id: &MachineId) {
    wait_for(&session.events(id), |e| matches!(e, Event::Connected(_)));
}

/// The `ssh` machine greets with `engine_id` and is closed before it is told anything.
fn ssh_is_closed_as_the_same_engine(session: &Session, ssh: &MachineId, engine_id: &str) {
    let mut route = FakeEngine::greeting(session.pipes[0].open(), engine_id);
    assert!(
        read_json::<serde_json::Value>(&mut route.0)
            .unwrap()
            .is_none()
    );
    drop(route);
    wait_for(&session.events(ssh), |e| {
        matches!(e, Event::Held(Held::SameEngine))
    });
}

#[test]
fn a_paired_route_wins_over_an_ssh_route_to_the_same_engine_whichever_came_first() {
    // The ssh route is first and connected: the paired one displaces it.
    let mut first = session("paired-after", &["a-box"]);
    let ssh = first.add("a-box");
    let mut route = FakeEngine::greeting(first.pipes[0].open(), "mac");
    route.handshake();
    connected(&first, &ssh);
    let paired = first.set.add(
        "mac",
        Route::Paired {
            credential: paired_engine("mac").credential,
        },
    );
    connected(&first, &paired);
    assert!(
        read_json::<serde_json::Value>(&mut route.0)
            .unwrap()
            .is_none()
    );
    drop(route);
    wait_for(&first.events(&ssh), |e| {
        matches!(e, Event::Held(Held::SameEngine))
    });
    first.finish();

    // The paired route is first: the ssh route that answers with its engine is closed.
    let mut second = session("paired-first", &["a-box"]);
    let paired = second.set.add(
        "mac",
        Route::Paired {
            credential: paired_engine("mac").credential,
        },
    );
    connected(&second, &paired);
    let ssh = second.add("a-box");
    ssh_is_closed_as_the_same_engine(&second, &ssh, "mac");
    second.finish();
}

#[test]
fn the_local_engine_wins_over_a_paired_route_that_was_connected_first() {
    let mut session = session("paired-local", &[]);
    let paired = session.set.add(
        "mac",
        Route::Paired {
            credential: paired_engine("mac").credential,
        },
    );
    connected(&session, &paired);
    let _local = local_answers_as(&session, "mac");
    wait_for(&session.events(&paired), |e| {
        matches!(e, Event::Held(Held::SameEngine))
    });
    session.finish();
}

#[test]
fn removing_a_paired_machine_revokes_this_computers_device_there_first() {
    let mut session = session("paired-revoke", &[]);
    let engine = paired_engine("mac");
    let paired = session.set.add(
        "mac",
        Route::Paired {
            credential: engine.credential,
        },
    );
    connected(&session, &paired);
    assert_eq!(session.set.remove(&paired), Removal::Removed);
    let revoke = engine.asked.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(revoke["params"]["deviceId"], DEVICE_ID);
    assert!(session.set.saved().is_empty());
    session.finish();
}

#[test]
fn a_paired_machine_that_cannot_be_reached_is_forgotten_and_still_listed_there() {
    let mut session = session("paired-dead", &[]);
    let paired = session.set.add(
        "mac",
        Route::Paired {
            credential: dead_credential("mac"),
        },
    );
    assert_eq!(session.set.remove(&paired), Removal::StillListed);
    assert!(session.set.machine(&paired).is_none() && session.set.saved().is_empty());
    session.finish();
}
