//! Regression tests for connection lifecycle, typing priority, wake, and stop.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use serde_json::{Value, json};
use soyeht_client::{Command, Engine, Event};
use soyeht_platform::local::Listener;
use soyeht_protocol::method;
use std::{io::Read, path::PathBuf, time::Duration};

#[path = "support/fake_engine.rs"]
mod fake_engine;
use fake_engine::{FakeEngine, accept_connected, listen, wait_for};

fn open_connected(
    name: &str,
) -> (
    Listener,
    PathBuf,
    Engine,
    async_channel::Receiver<Event>,
    FakeEngine,
) {
    let (listener, path) = listen(name);
    let (engine, inbox) = Engine::start(path.clone());
    let remote = accept_connected(&listener, &inbox);
    (listener, path, engine, inbox, remote)
}

fn finish(engine: &Engine, remote: Option<FakeEngine>, path: &PathBuf) {
    engine.stop();
    drop(remote);
    // ignored: temp socket file may already be gone.
    let _ = std::fs::remove_file(path);
}

#[test]
fn engine_input_does_not_wait_behind_a_slow_command_or_subscribes() {
    let (_listener, path, engine, _inbox, mut remote) = open_connected("input-lane");
    engine
        .send(Command::Focus {
            pane_id: "t1".into(),
        })
        .unwrap();
    engine
        .send(Command::Subscribe {
            pane_id: "t1".into(),
        })
        .unwrap();
    engine
        .send(Command::Input {
            pane_id: "t1".into(),
            bytes: b"ab".to_vec(),
        })
        .unwrap();
    remote
        .0
        .set_read_timeout(Some(Duration::from_secs(2)))
        .unwrap();
    let input = loop {
        let req = remote.request();
        if req["method"] == method::PANE_INPUT {
            break req;
        }
    };
    assert_eq!(input["params"]["paneId"], "t1");
    remote.reply(&input, json!({"acceptedBytes": 2}));
    finish(&engine, Some(remote), &path);
}

#[test]
fn engine_subscribe_does_not_block_user_commands() {
    let (_listener, path, engine, _inbox, mut remote) = open_connected("sub-lane");
    engine
        .send(Command::Subscribe {
            pane_id: "t1".into(),
        })
        .unwrap();
    engine
        .send(Command::Focus {
            pane_id: "t1".into(),
        })
        .unwrap();
    remote
        .0
        .set_read_timeout(Some(Duration::from_secs(2)))
        .unwrap();
    let focus = loop {
        let req = remote.request();
        if req["method"] == method::PANE_FOCUS {
            break req;
        }
    };
    remote.reply(&focus, json!({}));
    finish(&engine, Some(remote), &path);
}

#[test]
fn engine_reconnect_does_not_run_queued_command_from_old_connection() {
    let (listener, path, engine, inbox, mut first) = open_connected("stale-cmd");
    engine
        .send(Command::Focus {
            pane_id: "t1".into(),
        })
        .unwrap();
    engine
        .send(Command::CreateTerminal {
            workspace_id: "w1".into(),
            harness: None,
            cwd: None,
            size: None,
            ticket: 42,
        })
        .unwrap();
    let _in_flight: Value = first.expect(method::PANE_FOCUS);
    drop(first);
    let mut second = FakeEngine::accept(&listener);
    second.handshake();
    wait_for(&inbox, |event| matches!(event, Event::Connected(_)));
    engine
        .send(Command::Focus {
            pane_id: "t1".into(),
        })
        .unwrap();
    let arrived = second.request();
    assert_eq!(arrived["method"], method::PANE_FOCUS);
    second.reply(&arrived, json!({}));
    finish(&engine, Some(second), &path);
}

#[test]
fn engine_wake_during_handshake_aborts_and_dials_again() {
    let (listener, path) = listen("wake-handshake");
    let (engine, inbox) = Engine::start(path.clone());
    let mut first = FakeEngine::accept(&listener);
    let _hello = first.expect(method::HELLO);
    engine.wake();
    let mut second = FakeEngine::accept(&listener);
    second.handshake();
    wait_for(&inbox, |event| matches!(event, Event::Connected(_)));
    drop(first);
    finish(&engine, Some(second), &path);
}

#[test]
fn engine_stop_during_greeting_closes_connection_at_once() {
    let (listener, path) = listen("stop-greeting");
    let (engine, _inbox) = Engine::start(path.clone());
    let mut stream = listener.accept().unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(1)))
        .unwrap();
    engine.stop();
    let mut byte = [0u8; 1];
    assert_eq!(stream.read(&mut byte).unwrap(), 0);
    // ignored: temp socket file may already be gone.
    let _ = std::fs::remove_file(&path);
}
