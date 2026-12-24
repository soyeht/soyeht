//! A paired engine for the tests: a WebSocket server that proves itself as the pairing link said,
//! serves the snapshot and the subscription, answers `device.revoke` and closes the connection
//! after it as the real engine does, and hands the other requests to the test. A device it has
//! revoked is refused as `unauthorized` at its next `hello`.
#![allow(dead_code)]

use crate::support::{Socket, accept_socket, read, send};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use ed25519_dalek::{Signature, Signer as _, SigningKey};
use serde_json::{Value, json};
use soyeht_client::device::Credential;
use soyeht_protocol::{ErrorKind, device_auth, error_code, method};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
    mpsc::{Receiver, Sender, channel},
};

pub const DEVICE_ID: &str = "0c9b6a52-1b2f-4f6e-9d3a-7a1e5f4b8c10";
const TOKEN: &str = "device-token-0123";

pub struct Paired {
    /// What the pairing link left on the device: the address, the key of the engine, the token.
    pub credential: Credential,
    /// The requests the engine got after the handshake, other than the snapshot and the
    /// subscription.
    pub asked: Receiver<Value>,
    /// The `hello` of each connection the engine read.
    pub hellos: Receiver<Value>,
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

/// How the engine ends the connection of a device that revokes itself.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Revoke {
    /// The answer, then the close: what the engine does.
    AnswersThenCloses,
    /// The close with no answer: an engine that closes the device's connections before the answer
    /// is queued (the answer may or may not arrive).
    ClosesFirst,
    /// The close with no answer, and the engine is gone: nothing answers the next dial.
    ClosesFirstAndGoesAway,
    /// An error that is not a refusal of the device: the device stays.
    Fails,
}

/// An engine that greets as `engine_id`. A paired machine whose engine does not run is one whose
/// credential has `address` of a port nothing listens on: use [`dead_credential`].
pub fn paired_engine(engine_id: &str) -> Paired {
    paired_engine_that(engine_id, Revoke::AnswersThenCloses)
}

/// As [`paired_engine`], ending a self-revocation as `revoke` says. It takes connections one after
/// the other, up to a few.
pub fn paired_engine_that(engine_id: &str, revoke: Revoke) -> Paired {
    let usual = Manner::of(engine_id);
    serving(engine_id, Manner { revoke, ..usual })
}

/// An engine that refuses every `hello` with `refusal`.
pub fn paired_engine_refusing(engine_id: &str, refusal: ErrorKind) -> Paired {
    let usual = Manner::of(engine_id);
    let refusal = Some(refusal);
    serving(engine_id, Manner { refusal, ..usual })
}

/// An engine that asks for the person's code to pair a device (`pairing-code`), as on Linux.
pub fn paired_engine_asking_for_a_code(engine_id: &str) -> Paired {
    let usual = Manner::of(engine_id);
    let capabilities = &["pairing-code"];
    serving(
        engine_id,
        Manner {
            capabilities,
            ..usual
        },
    )
}

/// An engine that greets as `engine_id` but signs with another key than the pairing link named: not
/// the engine the device paired with.
pub fn impostor(engine_id: &str) -> Paired {
    let usual = Manner::of(engine_id);
    let signing = [0x22; 32];
    serving(engine_id, Manner { signing, ..usual })
}

/// An engine that answers at the address of the machine `engine_id` but greets as `greets_as`: the
/// engine of another machine, which this computer has a credential for.
pub fn greeting_as(engine_id: &str, greets_as: &str) -> Paired {
    serving(engine_id, Manner::of(greets_as))
}

/// The key the credential of a paired machine names.
const NAMED_KEY: [u8; 32] = [0x11; 32];

/// What an engine does that a paired one may do otherwise.
struct Manner<'a> {
    greets_as: &'a str,
    revoke: Revoke,
    /// The key it signs with: [`NAMED_KEY`] for the engine the device paired with.
    signing: [u8; 32],
    capabilities: &'static [&'static str],
    /// What every `hello` is refused with, when it is.
    refusal: Option<ErrorKind>,
}

impl<'a> Manner<'a> {
    /// The paired engine itself, which greets as `greets_as` and accepts the device.
    fn of(greets_as: &'a str) -> Self {
        Self {
            greets_as,
            revoke: Revoke::AnswersThenCloses,
            signing: NAMED_KEY,
            capabilities: &[],
            refusal: None,
        }
    }
}

/// The engine at the address of the machine `engine_id`, which behaves as the [`Manner`] says.
fn serving(engine_id: &str, manner: Manner) -> Paired {
    let Manner {
        greets_as,
        revoke,
        signing,
        capabilities,
        refusal,
    } = manner;
    let (engine, device) = (
        SigningKey::from_bytes(&signing),
        SigningKey::from_bytes(&[7; 32]),
    );
    let (tell, asked) = channel();
    let (tell_hello, hellos) = channel();
    let (id, signer, verifier) = (greets_as.to_owned(), engine.clone(), device.verifying_key());
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let address = listener.local_addr().unwrap();
    let revoked = Arc::new(AtomicBool::new(refusal.is_some()));
    let engine = Engine {
        id,
        signer,
        device: verifier,
        tell,
        hellos: tell_hello,
        revoke,
        revoked,
        refusal: refusal.unwrap_or(ErrorKind::Unauthorized),
        capabilities,
    };
    std::thread::spawn(move || {
        for _ in 0..4 {
            let Ok((stream, _)) = listener.accept() else {
                return;
            };
            let engine = engine.clone();
            let revoked = Arc::clone(&engine.revoked);
            // Connections are served side by side, as an engine serves them. One that goes away is
            // served here, so that nothing is accepted after it.
            let connection = std::thread::spawn(move || {
                if let Some(mut socket) = accept_socket(stream) {
                    script(&mut socket, &engine);
                }
            });
            if revoke == Revoke::ClosesFirstAndGoesAway {
                // ignored: a connection that panicked has failed its test already.
                let _ = connection.join();
                if revoked.load(Ordering::Acquire) {
                    return;
                }
            }
        }
    });
    Paired {
        credential: credential(
            engine_id,
            &address.to_string(),
            &SigningKey::from_bytes(&NAMED_KEY),
            &device,
        ),
        asked,
        hellos,
    }
}

/// A credential for an engine that is not there.
pub fn dead_credential(engine_id: &str) -> Credential {
    let address = std::net::TcpListener::bind(("127.0.0.1", 0))
        .unwrap()
        .local_addr()
        .unwrap();
    let (engine, device) = (
        SigningKey::from_bytes(&NAMED_KEY),
        SigningKey::from_bytes(&[7; 32]),
    );
    credential(engine_id, &address.to_string(), &engine, &device)
}

/// What one connection of the engine needs.
#[derive(Clone)]
struct Engine {
    id: String,
    signer: SigningKey,
    device: ed25519_dalek::VerifyingKey,
    tell: Sender<Value>,
    hellos: Sender<Value>,
    revoke: Revoke,
    revoked: Arc<AtomicBool>,
    /// What the `hello` of a refused device is answered.
    refusal: ErrorKind,
    capabilities: &'static [&'static str],
}

fn script(socket: &mut Socket, engine: &Engine) {
    let nonce = [9_u8; 32];
    send(
        socket,
        &json!({"jsonrpc": "2.0", "method": "auth.challenge",
        "params": {"nonce": STANDARD.encode(nonce), "engineId": &engine.id}}),
    );
    let Some(hello) = read(socket) else { return };
    // ignored: a test that no longer listens has nothing to be told.
    let _ = engine.hellos.send(hello.clone());
    if engine.revoked.load(Ordering::Acquire) {
        send(
            socket,
            &json!({"jsonrpc": "2.0", "id": hello["id"], "error": {
            "code": error_code(&engine.refusal), "message": "The engine's own words",
            "data": {"kind": &engine.refusal}}}),
        );
        return;
    }
    let theirs = verified_hello(&hello, &nonce, &engine.id, &engine.device);
    let answer = device_auth::engine_hello_bytes(&nonce, &theirs, &engine.id, DEVICE_ID);
    send(
        socket,
        &json!({"jsonrpc": "2.0", "id": hello["id"], "result": {
        "engineVersion": "0", "protocolVersion": 1, "connectionId": "c1", "role": "human_device",
        "capabilities": [], "dbId": "db",
        "machine": {"name": "mac", "system": "macos"},
        "engineProof": STANDARD.encode(engine.signer.sign(&answer).to_bytes())}}),
    );
    while let Some(request) = read(socket) {
        let result = match request["method"].as_str().unwrap() {
            method::STATE_SNAPSHOT | method::EVENTS_SUBSCRIBE => {
                answered_state_with(socket, &request, engine.capabilities)
            }
            method::DEVICE_REVOKE => {
                // ignored: a test that no longer listens has nothing to be told.
                let _ = engine.tell.send(request.clone());
                engine.revoked.store(true, Ordering::Release);
                match engine.revoke {
                    Revoke::ClosesFirst | Revoke::ClosesFirstAndGoesAway => return,
                    Revoke::Fails => {
                        engine.revoked.store(false, Ordering::Release);
                        refuse(socket, &request, &ErrorKind::InternalError, "No");
                        continue;
                    }
                    Revoke::AnswersThenCloses => {}
                }
                let result = json!({"deviceId": request["params"]["deviceId"]});
                send(
                    socket,
                    &json!({"jsonrpc": "2.0", "id": request["id"], "result": result}),
                );
                // The device's connection closes after the answer.
                return;
            }
            method::PROJECT_TRUST_SET => {
                // What a paired engine says of a decision it does not give this device.
                refuse(
                    socket,
                    &request,
                    &ErrorKind::ForbiddenRole,
                    "This device does not decide that",
                );
                continue;
            }
            _ => continue,
        };
        send(
            socket,
            &json!({"jsonrpc": "2.0", "id": request["id"], "result": result}),
        );
    }
}

/// Answers `request` with an error of `kind`.
fn refuse(socket: &mut Socket, request: &Value, kind: &ErrorKind, message: &str) {
    send(
        socket,
        &json!({"jsonrpc": "2.0", "id": request["id"], "error": {
        "code": error_code(kind), "message": message, "data": {"kind": kind}}}),
    );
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
    answered_state_with(socket, request, &[])
}

/// As [`answered_state`], with the engine offering `capabilities`.
pub fn answered_state_with(socket: &mut Socket, request: &Value, capabilities: &[&str]) -> Value {
    if request["method"] != method::STATE_SNAPSHOT {
        return json!({"subscriptionId": "sub", "through": "7"});
    }
    let part = |index: u32, section: &str, data: Value| {
        json!({"jsonrpc": "2.0", "method": "state.snapshot_part", "params": {
        "snapshotId": "s1", "index": index, "of": 2, "section": section, "data": data}})
    };
    send(
        socket,
        &part(
            0,
            "workspaces",
            json!([{"workspaceId": "w1", "name": "api", "path": "/work", "layout": {}}]),
        ),
    );
    send(socket, &part(1, "capabilities", json!(capabilities)));
    json!({"snapshotId": "s1", "cursor": "7", "parts": 2})
}
