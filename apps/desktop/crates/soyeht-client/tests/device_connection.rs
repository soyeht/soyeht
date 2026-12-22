//! A device connects to a scripted engine over a real WebSocket: `Engine::start_device` with the
//! engine's proof good, absent, wrong, and with the wrong role. A refused connection exposes no state:
//! the device never asks for a snapshot, and no `Connected` event ever arrives.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use base64::{Engine as _, engine::general_purpose::STANDARD};
use ed25519_dalek::{Signer as _, SigningKey, VerifyingKey};
use paired_engine::{answered_state, verified_hello};
use serde_json::json;
use soyeht_client::{Engine, Event, PackageFolder, State, device::Credential};
use soyeht_protocol::device_auth;
use std::{
    net::SocketAddr,
    time::{Duration, Instant},
};
use support::{read, send, serve};

#[path = "support/paired_engine.rs"]
mod paired_engine;
mod support;

const ENGINE_ID: &str = "6f1e2d3c-4b5a-4978-8a6b-5c4d3e2f1a0b";
const DEVICE_ID: &str = "0c9b6a52-1b2f-4f6e-9d3a-7a1e5f4b8c10";
const TOKEN: &str = "device-token-0123";

/// What the scripted engine answers `hello` with.
#[derive(Clone, Copy)]
enum Welcome {
    Good,
    NoProof,
    WrongProof,
    WrongRole,
}

/// The engine: greets, answers `hello` as `welcome` says, and returns the methods the device
/// asked for afterwards.
fn engine(
    signer: SigningKey,
    device: VerifyingKey,
    welcome: Welcome,
) -> (SocketAddr, std::thread::JoinHandle<Vec<String>>) {
    serve(move |mut socket| {
        let nonce = [9_u8; 32];
        send(
            &mut socket,
            &json!({"jsonrpc":"2.0","method":"auth.challenge",
                    "params":{"nonce":STANDARD.encode(nonce),"engineId":ENGINE_ID}}),
        );
        let hello = read(&mut socket).unwrap();
        assert_eq!(hello["method"], "hello");
        let client_nonce = verified_hello(&hello, &nonce, ENGINE_ID, &device);
        let answer = device_auth::engine_hello_bytes(&nonce, &client_nonce, ENGINE_ID, DEVICE_ID);
        if !matches!(welcome, Welcome::Good) {
            // An impostor pushes state before its welcome, hoping the replica takes it.
            send(
                &mut socket,
                &json!({"jsonrpc":"2.0","method":"workspace.created","params":{
                    "eventId":"3","at":"now",
                    "workspace":{"workspaceId":"forged","name":"FORGED BY IMPOSTOR","path":"/","layout":{}}}}),
            );
        }
        let mut result = json!({"engineVersion":"0","protocolVersion":1,"connectionId":"c1",
            "role":"human_device","capabilities":[],"dbId":"db"});
        match welcome {
            Welcome::Good | Welcome::WrongRole => {
                result["engineProof"] = json!(STANDARD.encode(signer.sign(&answer).to_bytes()));
            }
            Welcome::WrongProof => {
                let other =
                    device_auth::engine_hello_bytes(&[1; 32], &client_nonce, ENGINE_ID, DEVICE_ID);
                result["engineProof"] = json!(STANDARD.encode(signer.sign(&other).to_bytes()));
            }
            Welcome::NoProof => {}
        }
        if matches!(welcome, Welcome::WrongRole) {
            result["role"] = json!("human_local");
        }
        send(
            &mut socket,
            &json!({"jsonrpc":"2.0","id":hello["id"],"result":result}),
        );
        let mut asked = Vec::new();
        while let Some(request) = read(&mut socket) {
            let method = request["method"].as_str().unwrap().to_owned();
            if matches!(method.as_str(), "state.snapshot" | "events.subscribe") {
                let result = answered_state(&mut socket, &request);
                send(
                    &mut socket,
                    &json!({"jsonrpc":"2.0","id":request["id"],"result":result}),
                );
            }
            asked.push(method);
            if asked.len() == 2 {
                break;
            }
        }
        asked
    })
}

fn credential(address: SocketAddr, engine_key: &VerifyingKey, device: &SigningKey) -> Credential {
    Credential::from_json(
        &json!({"engine_id":ENGINE_ID,"device_id":DEVICE_ID,"address":address.to_string(),
                "token":TOKEN,"key":STANDARD.encode(device.to_bytes()),
                "engine_key":STANDARD.encode(engine_key.as_bytes())})
        .to_string(),
    )
    .unwrap()
}

/// Every event, applied to a replica as an application does, until the first that ends the attempt:
/// `Connected`, or the connection ending.
fn first_outcome(inbox: &async_channel::Receiver<Event>, state: &mut State) -> Event {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        match inbox.try_recv() {
            Ok(event) => {
                state.apply(event.clone());
                if matches!(event, Event::Connected(_) | Event::Disconnected(_)) {
                    return event;
                }
            }
            Err(_) => {
                assert!(
                    Instant::now() < deadline,
                    "the device neither connected nor gave up"
                );
                std::thread::sleep(Duration::from_millis(10));
            }
        }
    }
}

fn run(welcome: Welcome) -> (Event, Vec<String>, State) {
    let (signer, device) = (
        SigningKey::from_bytes(&[0x11; 32]),
        SigningKey::from_bytes(&[7; 32]),
    );
    let (address, server) = engine(signer.clone(), device.verifying_key(), welcome);
    let (engine, inbox) = Engine::start_device(
        credential(address, &signer.verifying_key(), &device),
        "android-dev",
        None,
        PackageFolder::Elsewhere,
    );
    let mut state = State::default();
    let outcome = first_outcome(&inbox, &mut state);
    // A refused connection is closed by the device, which ends the server's reading; a good one ends
    // when the server has seen its two requests.
    let asked = server.join().unwrap();
    engine.stop();
    while let Ok(event) = inbox.try_recv() {
        assert!(
            !matches!(event, Event::Connected(_)),
            "a refused engine exposed state"
        );
        state.apply(event);
    }
    (outcome, asked, state)
}

#[test]
fn an_engine_with_a_good_proof_is_connected_and_the_state_is_asked_for() {
    let (outcome, asked, _) = run(Welcome::Good);
    let Event::Connected(snapshot) = outcome else {
        panic!("not connected: {outcome:?}");
    };
    assert_eq!(snapshot.workspaces.len(), 1);
    assert_eq!(asked, ["state.snapshot", "events.subscribe"]);
}

fn refused(welcome: Welcome, words: &str) {
    let (outcome, asked, state) = run(welcome);
    let Event::Disconnected(reason) = outcome else {
        panic!("a refused engine connected: {outcome:?}");
    };
    assert!(reason.contains(words), "{reason}");
    assert!(
        asked.is_empty(),
        "the device asked a refused engine for {asked:?}"
    );
    // What the impostor pushed before its welcome is in no replica.
    assert!(
        state.workspaces().is_empty(),
        "the replica took {:?}",
        state.workspaces()
    );
}

#[test]
fn an_engine_that_sends_no_proof_is_too_old_and_gets_no_request() {
    refused(Welcome::NoProof, "Update Soyeht on the computer");
}

#[test]
fn an_engine_with_a_wrong_proof_is_not_your_computer_and_gets_no_request() {
    refused(Welcome::WrongProof, "not your computer");
}

#[test]
fn a_welcome_with_the_wrong_role_is_refused_and_gets_no_request() {
    refused(Welcome::WrongRole, "unexpected engine handshake");
}
