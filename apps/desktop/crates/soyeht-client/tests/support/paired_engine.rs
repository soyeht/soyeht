//! A paired engine for the tests: a WebSocket server that proves itself as the pairing link said,
//! serves the snapshot and the subscription, answers `device.revoke`, and hands the other
//! requests to the test.
#![allow(dead_code)]

use crate::support::{Socket, read, send, serve};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use ed25519_dalek::{Signature, Signer as _, SigningKey};
use serde_json::{Value, json};
use soyeht_client::device::Credential;
use soyeht_protocol::{device_auth, method};
use std::sync::mpsc::{Receiver, channel};

pub const DEVICE_ID: &str = "0c9b6a52-1b2f-4f6e-9d3a-7a1e5f4b8c10";
const TOKEN: &str = "device-token-0123";

pub struct Paired {
    /// What the pairing link left on the device: the address, the key of the engine, the token.
    pub credential: Credential,
    /// The requests the engine got after the handshake, other than the snapshot and the
    /// subscription.
    pub asked: Receiver<Value>,
}

/// The credential of an engine at `address`, which is the engine `engine_id`.
fn credential(
    engine_id: &str,
    address: &str,
    engine: &SigningKey,
    device: &SigningKey,
) -> Credential {
    let key = |key: &SigningKey| STANDARD.encode(key.to_bytes());
    Credential::from_json(
        &json!({"engine_id": engine_id, "device_id": DEVICE_ID, "address": address,
                "token": TOKEN, "key": key(device),
                "engine_key": STANDARD.encode(engine.verifying_key().as_bytes())})
        .to_string(),
    )
    .unwrap()
}

/// An engine that greets as `engine_id`. A paired machine whose engine does not run is one whose
/// credential has `address` of a port nothing listens on: use [`dead_credential`].
pub fn paired_engine(engine_id: &str) -> Paired {
    let (engine, device) = (
        SigningKey::from_bytes(&[0x11; 32]),
        SigningKey::from_bytes(&[7; 32]),
    );
    let (tell, asked) = channel();
    let (id, signer, verifier) = (engine_id.to_owned(), engine.clone(), device.verifying_key());
    let (address, _) = serve(move |mut socket| script(&mut socket, &id, &signer, &verifier, &tell));
    Paired {
        credential: credential(engine_id, &address.to_string(), &engine, &device),
        asked,
    }
}

/// A credential for an engine that is not there.
pub fn dead_credential(engine_id: &str) -> Credential {
    let address = std::net::TcpListener::bind(("127.0.0.1", 0))
        .unwrap()
        .local_addr()
        .unwrap();
    let (engine, device) = (
        SigningKey::from_bytes(&[0x11; 32]),
        SigningKey::from_bytes(&[7; 32]),
    );
    credential(engine_id, &address.to_string(), &engine, &device)
}

fn script(
    socket: &mut Socket,
    engine_id: &str,
    signer: &SigningKey,
    device: &ed25519_dalek::VerifyingKey,
    tell: &std::sync::mpsc::Sender<Value>,
) {
    let nonce = [9_u8; 32];
    send(
        socket,
        &json!({"jsonrpc": "2.0", "method": "auth.challenge",
        "params": {"nonce": STANDARD.encode(nonce), "engineId": engine_id}}),
    );
    let Some(hello) = read(socket) else { return };
    let theirs = verified_hello(&hello, &nonce, engine_id, device);
    let answer = device_auth::engine_hello_bytes(&nonce, &theirs, engine_id, DEVICE_ID);
    send(
        socket,
        &json!({"jsonrpc": "2.0", "id": hello["id"], "result": {
        "engineVersion": "0", "protocolVersion": 1, "connectionId": "c1", "role": "human_device",
        "capabilities": [], "dbId": "db",
        "engineProof": STANDARD.encode(signer.sign(&answer).to_bytes())}}),
    );
    while let Some(request) = read(socket) {
        let result = match request["method"].as_str().unwrap() {
            method::STATE_SNAPSHOT | method::EVENTS_SUBSCRIBE => answered_state(socket, &request),
            method::DEVICE_REVOKE => {
                let result = json!({"deviceId": request["params"]["deviceId"]});
                // ignored: a test that no longer listens has nothing to be told.
                let _ = tell.send(request.clone());
                result
            }
            _ => continue,
        };
        send(
            socket,
            &json!({"jsonrpc": "2.0", "id": request["id"], "result": result}),
        );
    }
}

/// The nonce of the device's `hello`, once its proof is checked: the bytes of `device_auth`, signed
/// by the device's own key.
pub fn verified_hello(
    hello: &Value,
    nonce: &[u8; 32],
    engine_id: &str,
    device: &ed25519_dalek::VerifyingKey,
) -> [u8; 32] {
    let params = &hello["params"];
    let theirs: [u8; 32] = STANDARD
        .decode(params["clientNonce"].as_str().unwrap())
        .unwrap()
        .try_into()
        .unwrap();
    let signed = device_auth::hello_bytes(nonce, &theirs, engine_id, TOKEN);
    let proof = STANDARD.decode(params["proof"].as_str().unwrap()).unwrap();
    device
        .verify_strict(&signed, &Signature::from_slice(&proof).unwrap())
        .unwrap();
    theirs
}

/// What the engine answers the snapshot and the subscription with: one workspace, at cursor 7.
pub fn answered_state(socket: &mut Socket, request: &Value) -> Value {
    if request["method"] != method::STATE_SNAPSHOT {
        return json!({"subscriptionId": "sub", "through": "7"});
    }
    send(
        socket,
        &json!({"jsonrpc": "2.0", "method": "state.snapshot_part", "params": {
        "snapshotId": "s1", "index": 0, "of": 1, "section": "workspaces",
        "data": [{"workspaceId": "w1", "name": "api", "path": "/work", "layout": {}}]}}),
    );
    json!({"snapshotId": "s1", "cursor": "7", "parts": 1})
}
