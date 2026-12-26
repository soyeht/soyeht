//! A device pairs with a scripted engine that signs what the real one signs, over a real WebSocket.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use base64::{Engine as _, engine::general_purpose::STANDARD};
use ed25519_dalek::{Signer as _, SigningKey, VerifyingKey};
use serde_json::json;
use soyeht_client::{
    Error,
    autostart::Autostart,
    device::{Cancel, Credential, PairingFailure, Progress, pair},
    machines::Set,
};
use soyeht_protocol::{DeviceKind, device_auth};
use support::{accept_socket, read, scratch, send, serve};

mod support;

const ENGINE_ID: &str = "6f1e2d3c-4b5a-4978-8a6b-5c4d3e2f1a0b";
const CODE: &str = "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";
/// A code as an engine that takes `codeId` writes it: not canonical base64url.
const ID_CODE: &str = "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAB";
const REQUEST: &str = "5d0b1c7e-2f3a-4a8b-9c6d-1e2f3a4b5c6d";

/// What the person on the computer does.
#[derive(Clone, Copy, PartialEq)]
enum Decision {
    Allows,
    /// Allows, and the computer's `pair.result` reaches the phone before the answer to its proof.
    AllowsFirst,
    Refuses,
    /// Never decides: the engine returns whether the phone's side of the connection ended.
    Never,
}

/// The greeting a server at the address opens with: anyone can send it, the engine's id being public.
fn greet(socket: &mut support::Socket) {
    send(
        socket,
        &json!({"jsonrpc":"2.0","method":"auth.challenge",
               "params":{"nonce":STANDARD.encode([9_u8; 32]),"engineId":ENGINE_ID}}),
    );
}

/// The engine of a pairing: `signer` is the key it answers with, `decision` the person's, which comes
/// at once unless it is `Never`.
fn engine(
    signer: SigningKey,
    decision: Decision,
) -> (std::net::SocketAddr, std::thread::JoinHandle<bool>) {
    engine_expecting(signer, decision, None)
}

/// As [`engine`], and the `deviceKind` of `pair.begin` has to be `kind`.
fn engine_expecting(
    signer: SigningKey,
    decision: Decision,
    kind: Option<&'static str>,
) -> (std::net::SocketAddr, std::thread::JoinHandle<bool>) {
    engine_of(signer, decision, kind, CODE)
}

/// As [`engine_expecting`], on a window of code `code`: the device names it by the code when an
/// engine from before `codeId` wrote it, and else by its id, without the code anywhere.
fn engine_of(
    signer: SigningKey,
    decision: Decision,
    kind: Option<&'static str>,
    code: &'static str,
) -> (std::net::SocketAddr, std::thread::JoinHandle<bool>) {
    serve(move |mut socket| {
        greet(&mut socket);
        let begin = read(&mut socket).unwrap();
        assert_eq!(begin["method"], "pair.begin");
        let params = &begin["params"];
        let id = (code == ID_CODE).then(|| device_auth::pair_code_id(code));
        assert_eq!(params["codeId"].as_str(), id.as_deref());
        assert_eq!(params["code"].as_str(), id.is_none().then_some(code));
        assert_eq!(begin.to_string().contains(code), id.is_none());
        // A device that sends no kind sends no field: the engine shows it as before.
        assert_eq!(params["deviceKind"].as_str(), kind);
        let device_key: [u8; 32] = STANDARD
            .decode(params["devicePublicKey"].as_str().unwrap())
            .unwrap()
            .try_into()
            .unwrap();
        let challenge = [3_u8; 32];
        let proof = signer.sign(&device_auth::engine_pair_bytes(
            REQUEST,
            &challenge,
            &device_key,
        ));
        send(
            &mut socket,
            &json!({"jsonrpc":"2.0","id":begin["id"],"result":{
                "requestId":REQUEST,"challenge":STANDARD.encode(challenge),
                "engineProof":STANDARD.encode(proof.to_bytes())}}),
        );
        let prove = read(&mut socket).unwrap();
        assert_eq!(prove["method"], "pair.prove");
        assert!(device_auth::pair_proof_matches(
            code,
            &device_key,
            &challenge,
            params["deviceName"].as_str().unwrap(),
            prove["params"]["proof"].as_str().unwrap(),
        ));
        // The newer engine of the tests is one that asks the person for a code (ADR 0164).
        let mut proved = json!({"status":"pending"});
        if code == ID_CODE {
            proved["approvalCode"] = json!("482913");
        }
        let answer = json!({"jsonrpc":"2.0","id":prove["id"],"result":proved});
        let result = match decision {
            Decision::Allows | Decision::AllowsFirst => {
                json!({"requestId":REQUEST,"approved":true,"deviceToken":"token-1","deviceId":"device-1"})
            }
            Decision::Refuses => json!({"requestId":REQUEST,"approved":false,"reason":"Not now."}),
            Decision::Never => {
                send(&mut socket, &answer);
                return read(&mut socket).is_none();
            }
        };
        let event = json!({"jsonrpc":"2.0","method":"pair.result","params":result});
        if decision == Decision::AllowsFirst {
            send(&mut socket, &event);
        }
        send(&mut socket, &answer);
        if decision != Decision::AllowsFirst {
            send(&mut socket, &event);
        }
        true
    })
}

fn link(address: std::net::SocketAddr, engine_key: &VerifyingKey) -> String {
    link_with(CODE, address, engine_key)
}

fn link_with(code: &str, address: std::net::SocketAddr, engine_key: &VerifyingKey) -> String {
    let key = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(engine_key.as_bytes());
    format!("soyeht-next://pair?engineId={ENGINE_ID}&address={address}&code={code}&engineKey={key}")
}

/// Pairs a phone with what `link` names: the access it got, and what it was told on the way.
fn paired(link: &str) -> (Credential, Vec<Progress>) {
    let mut seen = Vec::new();
    let mut tell = |progress| seen.push(progress);
    let credential = pair(link, "Phone", None, &mut tell, &Cancel::default()).unwrap();
    (credential, seen)
}

#[test]
fn a_device_pairs_with_the_engine_whose_key_the_link_names() {
    let engine_key = SigningKey::from_bytes(&[0x11; 32]);
    let (address, server) = engine(engine_key.clone(), Decision::Allows);
    let (credential, seen) = paired(&link(address, &engine_key.verifying_key()));
    server.join().unwrap();
    assert!(matches!(seen.first(), Some(Progress::Fingerprint(print)) if print.len() == 64));
    assert_eq!(seen.last(), Some(&Progress::WaitingForApproval));
    let saved = credential.to_json().unwrap();
    assert_eq!(Credential::from_json(&saved).unwrap(), credential);
    assert!(saved.contains("token-1") && saved.contains("device-1"));
}

#[test]
fn a_link_that_names_the_window_by_id_pairs_without_ever_sending_the_code() {
    let engine_key = SigningKey::from_bytes(&[0x11; 32]);
    let (address, server) = engine_of(engine_key.clone(), Decision::Allows, None, ID_CODE);
    let (_, seen) = paired(&link_with(ID_CODE, address, &engine_key.verifying_key()));
    server.join().unwrap();
    // The code that engine asks the person for is told before the wait, for the device to show.
    assert_eq!(
        seen[1..],
        [
            Progress::ApprovalCode("482 913".to_owned()),
            Progress::WaitingForApproval
        ]
    );
}

/// A server that is not the engine knows the engine's id, which is public, and answers as it
/// likes: it ends two connections and refuses the third as an engine from before `codeId` would.
/// Nothing it says makes the device send the code.
#[test]
fn a_server_that_is_not_the_engine_never_reads_the_code_of_a_link_that_names_the_window_by_id() {
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let address = listener.local_addr().unwrap();
    let server = std::thread::spawn(move || {
        let mut read_from_the_device = Vec::new();
        for attempt in 0..3 {
            let mut socket = accept_socket(listener.accept().unwrap().0).unwrap();
            greet(&mut socket);
            let begin = read(&mut socket).unwrap();
            if attempt == 2 {
                send(
                    &mut socket,
                    &json!({"jsonrpc":"2.0","id":begin["id"],"error":{"code":-32602,
                        "message":"missing field `code`","data":{"kind":"invalid_params"}}}),
                );
                assert!(read(&mut socket).is_none(), "the device asked again");
            }
            read_from_the_device.push(begin);
        }
        read_from_the_device
    });
    let named = SigningKey::from_bytes(&[0x11; 32]).verifying_key();
    let result = pair(
        &link_with(ID_CODE, address, &named),
        "Phone",
        None,
        &mut |_| {},
        &Cancel::default(),
    );
    assert!(matches!(result, Err(Error::Remote(_))), "{result:?}");
    for begin in server.join().unwrap() {
        assert!(!begin.to_string().contains(ID_CODE), "{begin}");
        assert!(begin["params"].get("code").is_none(), "{begin}");
        assert_eq!(
            begin["params"]["codeId"],
            device_auth::pair_code_id(ID_CODE)
        );
    }
}

#[test]
fn a_device_says_what_it_is_and_one_that_says_nothing_sends_no_field() {
    let engine_key = SigningKey::from_bytes(&[0x11; 32]);
    for (kind, sent) in [
        (Some(DeviceKind::Computer), Some("computer")),
        (Some(DeviceKind::Tablet), Some("tablet")),
        (None, None),
    ] {
        let (address, server) = engine_expecting(engine_key.clone(), Decision::Allows, sent);
        pair(
            &link(address, &engine_key.verifying_key()),
            "Laptop",
            kind,
            &mut |_| {},
            &Cancel::default(),
        )
        .unwrap();
        server.join().unwrap();
    }
}

#[test]
fn an_engine_that_does_not_hold_the_key_of_the_link_is_not_paired_with() {
    let impostor = SigningKey::from_bytes(&[0x22; 32]);
    let named = SigningKey::from_bytes(&[0x11; 32]);
    let (address, server) = engine(impostor, Decision::Allows);
    let result = pair(
        &link(address, &named.verifying_key()),
        "Phone",
        None,
        &mut |_| {},
        &Cancel::default(),
    );
    // The device stopped before it proved the code, so the scripted engine's later reads fail.
    assert!(server.join().is_err());
    assert!(matches!(
        result,
        Err(Error::Pairing(PairingFailure::NotYourMac))
    ));
}

#[test]
fn a_refusal_on_the_computer_is_told_in_the_computers_words() {
    let engine_key = SigningKey::from_bytes(&[0x11; 32]);
    let (address, server) = engine(engine_key.clone(), Decision::Refuses);
    let result = pair(
        &link(address, &engine_key.verifying_key()),
        "Phone",
        None,
        &mut |_| {},
        &Cancel::default(),
    );
    server.join().unwrap();
    assert!(matches!(
        result,
        Err(Error::Pairing(PairingFailure::Refused(reason))) if reason == "Not now."
    ));
}

#[test]
fn a_pairing_that_is_cancelled_ends_at_once_and_never_returns_the_access_the_computer_then_gives() {
    let engine_key = SigningKey::from_bytes(&[0x11; 32]);
    // The computer would allow access, but only after the phone has gone.
    let (address, server) = engine(engine_key.clone(), Decision::Never);
    let cancel = std::sync::Arc::new(Cancel::default());
    let stopper = std::sync::Arc::clone(&cancel);
    let link = link(address, &engine_key.verifying_key());
    let started = std::time::Instant::now();
    let result = pair(
        &link,
        "Phone",
        None,
        &mut |progress| {
            if progress == Progress::WaitingForApproval {
                // From another thread, as a person's tap is: the pairing is blocked reading.
                let stopper = std::sync::Arc::clone(&stopper);
                std::thread::spawn(move || {
                    std::thread::sleep(std::time::Duration::from_millis(100));
                    stopper.stop();
                });
            }
        },
        &cancel,
    );
    assert!(
        matches!(result, Err(Error::Pairing(PairingFailure::Cancelled))),
        "{result:?}"
    );
    assert!(
        started.elapsed() < std::time::Duration::from_secs(5),
        "the cancel waited for a frame"
    );
    assert!(server.join().unwrap(), "the connection was not closed");
    // A pairing that is stopped before it starts connects to nothing.
    let stopped = Cancel::default();
    stopped.stop();
    let result = pair(&link, "Phone", None, &mut |_| {}, &stopped);
    assert!(
        matches!(result, Err(Error::Pairing(PairingFailure::Cancelled))),
        "{result:?}"
    );
}

#[test]
fn a_pairing_stopped_after_the_computer_already_allowed_access_returns_no_credential() {
    let engine_key = SigningKey::from_bytes(&[0x11; 32]);
    // The allowance is in the phone's hands before the phone asks for it: stopping then is the one
    // thing between it and a credential.
    let (address, server) = engine(engine_key.clone(), Decision::AllowsFirst);
    let cancel = Cancel::default();
    let result = pair(
        &link(address, &engine_key.verifying_key()),
        "Phone",
        None,
        &mut |progress| {
            if progress == Progress::WaitingForApproval {
                cancel.stop();
            }
        },
        &cancel,
    );
    assert!(
        matches!(result, Err(Error::Pairing(PairingFailure::Cancelled))),
        "{result:?}"
    );
    server.join().unwrap();
}

#[test]
fn a_computer_that_pairs_with_another_says_it_is_a_computer_and_a_refusal_adds_nothing() {
    let engine_key = SigningKey::from_bytes(&[0x11; 32]);
    let (address, server) =
        engine_expecting(engine_key.clone(), Decision::Allows, Some("computer"));
    // A session with no engine and no machine yet: it holds nothing the link could name.
    let directory = scratch("pairing");
    let none = directory.join("no-ssh");
    let set = Set::open_with(directory.join("e.sock"), Autostart::Off, None, none);
    let pairing = set.pairing();
    let pair_at = |address| {
        let link = link(address, &engine_key.verifying_key());
        pairing.pair(&link, "Studio", &mut |_| {}, &Cancel::default())
    };
    let credential = pair_at(address).unwrap();
    server.join().unwrap();
    assert_eq!(credential.engine_id(), ENGINE_ID);
    // The owner of the other computer refuses: the words are theirs and no credential is made.
    let (address, server) =
        engine_expecting(engine_key.clone(), Decision::Refuses, Some("computer"));
    let refused = pair_at(address);
    server.join().unwrap();
    assert!(matches!(refused, Err(Error::Pairing(_))), "{refused:?}");
    drop(set);
    std::fs::remove_dir_all(&directory).unwrap();
}
