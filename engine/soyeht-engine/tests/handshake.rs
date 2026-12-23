//! Refused handshakes: what a client that reconnects can learn from the answer.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use serde_json::{Value, json};
use soyeht_platform::local::connect;
use soyeht_protocol::frame::Frame;

mod support;
use support::*;

/// Sends a `hello` with `params` over a fresh local connection and returns the answer.
fn hello_with(rig: &Rig, params: Value) -> Value {
    let mut socket = connect(&rig.path.join("engine.sock")).unwrap();
    socket
        .set_read_timeout(Some(ASYNC_ASSERTION_TIMEOUT))
        .unwrap();
    let Some(Frame::Json(challenge)) = Frame::read_from(&mut socket).unwrap() else {
        panic!("challenge")
    };
    assert_eq!(
        serde_json::from_slice::<Value>(&challenge).unwrap()["method"],
        "auth.challenge"
    );
    let request = json!({"jsonrpc":"2.0","id":1,"method":"hello","params":params});
    Frame::Json(serde_json::to_vec(&request).unwrap())
        .write_to(&mut socket)
        .unwrap();
    let Some(Frame::Json(answer)) = Frame::read_from(&mut socket).unwrap() else {
        panic!("hello answer")
    };
    serde_json::from_slice(&answer).unwrap()
}

fn hello(rig: &Rig, capabilities: Value) -> Value {
    hello_with(
        rig,
        json!({"client":"second-app","clientVersion":"1","protocolVersion":1,
            "capabilities":capabilities}),
    )
}

/// A client offers "Move to..." only between engines that list it (contract 26, section 9.1): in the
/// greeting, and in the snapshot a client reads again after a reconnect.
#[test]
fn the_engine_lists_the_move_of_a_session_in_welcome_and_in_the_snapshot() {
    let rig = Rig::new();
    let listed = |offered: &[Value]| {
        offered
            .iter()
            .filter(|name| *name == "session-move")
            .count()
    };
    let welcome = hello(&rig, json!([]));
    let offered = welcome["result"]["capabilities"].as_array().unwrap();
    assert_eq!(listed(offered), 1, "{offered:?}");
    assert_eq!(listed(&rig.client().section("capabilities")), 1);
}

#[test]
fn a_second_web_host_is_refused_as_unavailable_not_as_unauthorized() {
    let rig = Rig::new();
    let _host = Client::new_with_capabilities(rig.path.join("engine.sock"), json!(["web_host"]));

    let refused = hello(&rig, json!(["web_host"]));
    assert_eq!(refused["error"]["data"]["kind"], "web_host_unavailable");

    // The same client is welcome as an ordinary Mac connection.
    let welcome = hello(&rig, json!([]));
    assert_eq!(welcome["result"]["role"], "human_local");
}

#[test]
fn an_unknown_agent_binding_is_unauthorized() {
    let rig = Rig::new();
    let answer = hello_with(
        &rig,
        json!({"client":"soyeht-mcp","clientVersion":"1","protocolVersion":1,
            "binding":"a-binding-the-engine-never-issued"}),
    );
    assert_eq!(answer["error"]["data"]["kind"], "unauthorized");
    assert_eq!(answer["error"]["message"], "Unknown agent binding");
}

/// ADR 0161: the engine serves every version from its floor to its own. A client built for a later
/// version (a phone updated before the computer) is welcomed at the engine's version, and the
/// client decides whether it can speak that version. Today the engine compares for equality and
/// answers `protocol_version_unsupported`, so the client cannot even learn which version to speak.
#[test]
fn a_client_newer_than_the_engine_is_welcomed_at_the_engines_version() {
    let rig = Rig::new();
    let answer = hello_with(
        &rig,
        json!({"client":"newer-app","clientVersion":"9",
            "protocolVersion":soyeht_protocol::limits::PROTOCOL_VERSION + 1}),
    );
    assert_eq!(
        answer["result"]["protocolVersion"],
        soyeht_protocol::limits::PROTOCOL_VERSION,
        "a newer client is welcomed at the engine's version: {answer}"
    );
    assert_eq!(answer["result"]["role"], "human_local", "{answer}");
}
