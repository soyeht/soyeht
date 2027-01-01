use super::*;
use crate::ports::testing::{FixedClock, MemoryStore};
use soyeht_protocol::{ErrorKind, Role};

/// The signed app's rule, which every system can run.
struct SignedAppRule;

impl crate::hooks::Hooks for SignedAppRule {
    fn pairing_approval(&self) -> Option<Approval> {
        Some(Approval::SignedApp)
    }
}

fn pending(expires: i64) -> Pending {
    Pending {
        id: "request".into(),
        code: "123456".into(),
        name: "Phone".into(),
        key: "key".into(),
        challenge: [7; 32],
        proved: false,
        approved: None,
        token: None,
        device: None,
        expires,
        node: None,
        node_name: None,
        kind: None,
    }
}

#[test]
fn a_request_the_store_does_not_hold_is_unauthorized_and_one_it_holds_is_returned() {
    // Whether a request has run out is the store's to say (`soyeht-store`'s tests hold that, on the
    // real database); this is what the engine makes of its answer.
    let mut store = MemoryStore::default();
    store
        .pair_requests
        .insert("request".into(), serde_json::to_value(pending(11)).unwrap());
    let clock = FixedClock(10_000);
    assert_eq!(
        active_pending(&store, &clock, "request").unwrap().name,
        "Phone"
    );
    let error = active_pending(&store, &clock, "another").unwrap_err();
    assert_eq!(errors::kind(&error), ErrorKind::Unauthorized);
}

#[tokio::test]
async fn pairing_is_decided_by_the_mac_app_and_never_by_a_paired_device() {
    use crate::outbox;
    use soyeht_protocol::Actor;
    let directory = std::env::temp_dir().join(format!("soyeht-pairing-roles-{}", Uuid::new_v4()));
    std::fs::create_dir(&directory).unwrap();
    let mut core = Core::open_with(&directory, std::sync::Arc::new(SignedAppRule)).unwrap();
    let (local_outbox, _local) = outbox::channel();
    // A shell or script on the local socket, and the signed app (a peer the system attests).
    let local = core.connect(true, false, local_outbox).unwrap();
    let (app_outbox, _app) = outbox::channel();
    let app = core.connect(true, true, app_outbox).unwrap();
    for connection in [&local, &app] {
        let hello = json!({"jsonrpc":"2.0","id":1,"method":"hello","params":{
            "client":"roles-test","clientVersion":"1","protocolVersion":1}});
        core.dispatch(connection, hello).unwrap();
    }
    let (device_outbox, _device) = outbox::channel();
    let phone = core.connect(false, false, device_outbox).unwrap();
    core.clients.get_mut(&phone).unwrap().actor = Some(Actor {
        role: Role::HumanDevice,
        client: "phone".into(),
        device_id: Some("device-1".into()),
        pane_id: None,
    });
    // The error kind of each call, or `None` when it went through.
    let mut kinds = |connection: &str| {
        let calls = [
            ("device.pair.start", json!({})),
            (
                "device.pair.decide",
                json!({"requestId":"r","approve":true}),
            ),
            ("device.revoke", json!({"deviceId":"device-2"})),
            ("device.revoke", json!({"deviceId":"device-1"})),
        ];
        calls.map(|(method, mut params)| {
            params["idempotencyKey"] = json!(Uuid::new_v4().to_string());
            let request = json!({"jsonrpc":"2.0","id":1,"method":method,"params":params});
            core.dispatch(connection, request)
                .err()
                .map(|error| errors::kind(&error))
        })
    };

    // A device is refused all but its own revocation, which gets as far as the lookup.
    assert_eq!(
        kinds(&phone),
        [
            Some(ErrorKind::ForbiddenRole),
            Some(ErrorKind::ForbiddenRole),
            Some(ErrorKind::ForbiddenRole),
            Some(ErrorKind::NotFound)
        ]
    );
    // The app keeps all of them: the window opens, the rest find nothing to act on.
    let app_kinds = || {
        [
            None,
            Some(ErrorKind::Unauthorized),
            Some(ErrorKind::NotFound),
            Some(ErrorKind::NotFound),
        ]
    };
    assert_eq!(kinds(&app), app_kinds());
    // A shell cannot open a window, decide a request or revoke a device, on any system.
    let refused = || Some(ErrorKind::ForbiddenRole);
    assert_eq!(kinds(&local), [refused(), refused(), refused(), refused()]);
    drop(core);
    std::fs::remove_dir_all(directory).unwrap();
}

/// An engine that is not signed refuses even the app, and says why.
#[cfg(target_os = "macos")]
#[tokio::test]
async fn an_unsigned_engine_says_why_it_cannot_tell_the_app_from_a_shell() {
    let (client, _server) = tokio::net::UnixStream::pair().unwrap();
    let token = ui_attestation::peer_audit_token(&client).unwrap();
    assert!(!ui_attestation::signed_ui_peer(
        token,
        &soyeht_protocol::profile::DEV
    ));
    assert!(ui_attestation::engine_cannot_attest());
    assert!(
        refusal(true, Approval::SignedApp)
            .to_string()
            .contains("does not carry the Soyeht signature")
    );
    assert!(
        !refusal(false, Approval::SignedApp)
            .to_string()
            .contains("does not carry the Soyeht signature")
    );
}

/// Where nothing is attested, the refusal says the app cannot yet prove itself, not that the
/// person should use an app that has no way to be believed.
#[cfg(not(target_os = "macos"))]
#[test]
fn a_system_without_attestation_says_the_app_cannot_yet_prove_itself() {
    assert!(!ui_attestation::available());
    let message = refusal(true, Approval::SignedApp).to_string();
    assert!(message.contains("cannot yet prove itself"), "{message}");
    assert!(message.contains("Soyeht app"), "{message}");
}

#[tokio::test]
async fn tailnet_reachability_reaches_status_pairing_and_live_clients() {
    use crate::{dispatch::Outcome, network, outbox};
    use soyeht_protocol::{EngineReachabilityReason, frame::Frame};
    let directory = std::env::temp_dir().join(format!("soyeht-reachability-{}", Uuid::new_v4()));
    std::fs::create_dir(&directory).unwrap();
    let mut core = Core::open(&directory).unwrap();
    let (outbox, mut receiver) = outbox::channel();
    let connection = core.connect(true, true, outbox).unwrap();
    let _challenge = receiver.next().await.unwrap().unwrap();
    let hello = json!({"jsonrpc":"2.0","id":1,"method":"hello","params":{
        "client":"reachability-test","clientVersion":"1","protocolVersion":1}});
    core.dispatch(&connection, hello).unwrap();
    core.clients.get_mut(&connection).unwrap().events = true;
    let call = |core: &mut Core, id: u32, method: &str| {
        let params = json!({"idempotencyKey":Uuid::new_v4().to_string()});
        let request = json!({"jsonrpc":"2.0","id":id,"method":method,"params":params});
        match core.dispatch(&connection, request).unwrap() {
            Outcome::Reply(result) => result,
            _ => panic!("{method} did not reply"),
        }
    };
    let loopback = core.pairing.address.clone();

    let missing = network::unreachable(EngineReachabilityReason::TailnetAddressNotFound);
    let update = |reachability, pair_address| TailnetUpdate {
        reachability,
        pair_address,
    };
    core.apply_tailnet(update(missing.clone(), None), &loopback)
        .unwrap();
    let status = call(&mut core, 2, "engine.status");
    assert_eq!(
        status["reachability"],
        json!({"remote":false,"reason":"tailnet_address_not_found"})
    );
    let pair = call(&mut core, 3, "device.pair.start");
    assert_eq!(pair["reachability"]["remote"], false);
    assert!(pair["uri"].as_str().unwrap().contains(&loopback));

    let tailnet: std::net::SocketAddr = "100.64.0.9:7777".parse().unwrap();
    core.apply_tailnet(update(network::reachable(), Some(tailnet)), &loopback)
        .unwrap();
    let other_tailnet: std::net::SocketAddr = "100.64.0.10:7777".parse().unwrap();
    core.apply_tailnet(update(network::reachable(), Some(other_tailnet)), &loopback)
        .unwrap();
    // The same address again with the same reachability publishes nothing.
    core.apply_tailnet(update(network::reachable(), Some(other_tailnet)), &loopback)
        .unwrap();
    let mut announced = vec![];
    while let Ok(Some(packet)) =
        tokio::time::timeout(std::time::Duration::from_millis(50), receiver.next())
            .await
            .unwrap_or(Ok(None))
    {
        if let Frame::Json(bytes) = packet.frame {
            let message: Value = serde_json::from_slice(&bytes).unwrap();
            if message["method"] == "engine.reachability_changed" {
                announced.push(message["params"].clone());
            }
        }
    }
    assert_eq!(
        announced,
        [
            json!({"remote":false,"reason":"tailnet_address_not_found"}),
            json!({"remote":true}),
            json!({"remote":true})
        ]
    );
    assert_eq!(
        call(&mut core, 4, "engine.status")["reachability"]["remote"],
        true
    );
    let pair = call(&mut core, 5, "device.pair.start");
    assert!(
        pair["uri"]
            .as_str()
            .unwrap()
            .contains("address=100.64.0.10:7777")
    );
    drop(core);
    std::fs::remove_dir_all(directory).unwrap();
}

struct Begun {
    phone: String,
    begin_params: Value,
    prove_params: Value,
    request: String,
    code: String,
}

fn begin_and_prove(rig: &mut code_tests::Rig, app: &str, seed: u8, idem: &str) -> Begun {
    let window = rig.open_window(app);
    let phone = rig.connect(false, false);
    let pubkey = STANDARD.encode(code_tests::key(seed).verifying_key().to_bytes());
    let begin_params = json!({"code":window,"deviceName":"Test phone",
        "devicePublicKey":pubkey,"idempotencyKey":idem});
    let begun = rig
        .call(&phone, "pair.begin", begin_params.clone())
        .unwrap();
    let prove_params = test_device::prove_params(&window, seed, "Test phone", &begun);
    let proved = rig
        .call(&phone, "pair.prove", prove_params.clone())
        .unwrap();
    Begun {
        phone,
        begin_params,
        prove_params,
        request: begun["requestId"].as_str().unwrap().to_owned(),
        code: proved["approvalCode"].as_str().unwrap().to_owned(),
    }
}

async fn replay_pair_result(rig: &mut code_tests::Rig, begun: &Begun) -> Value {
    let phone = rig.connect(false, false);
    let replayed = rig
        .call(&phone, "pair.begin", begun.begin_params.clone())
        .unwrap();
    assert_eq!(replayed["requestId"], begun.request);
    rig.notifications(&phone).await;
    let proved = rig
        .call(&phone, "pair.prove", begun.prove_params.clone())
        .unwrap();
    assert!(proved.get("approvalCode").is_none(), "{proved}");
    code_tests::pair_result(rig, &phone).await
}

fn trigger_tailnet_change(rig: &mut code_tests::Rig, app: &str, tailnet: &str, seed: u8) {
    let id = crate::test_hooks::fixture_identity(tailnet, crate::test_hooks::FIXTURE_NODE_KEY);
    rig.peers.set_identity(Some(id));
    let window = rig.open_window(app);
    let phone = rig.connect(false, false);
    let answer = code_tests::begin(rig, &phone, &window, "Test phone", seed);
    assert_eq!(code_tests::kind(&answer), ErrorKind::Unauthorized);
}

#[tokio::test]
async fn approved_request_replays_token_after_window_is_gone() {
    let mut rig = code_tests::Rig::new(Approval::PersonsCode);
    let app = rig.connect(true, false);
    let begun = begin_and_prove(&mut rig, &app, 61, "approved-replay");
    code_tests::decide(&mut rig, &app, &begun.request, Some(&begun.code)).unwrap();
    rig.core.disconnect(&app).unwrap();
    // After the app disconnected (window no longer held), the phone still gets its token.
    let result = replay_pair_result(&mut rig, &begun).await;
    assert_eq!(result["approved"], true);
    let token = result["deviceToken"].as_str().unwrap().to_owned();
    assert!(result["deviceId"].is_string());

    // After an engine restart, the approved request still answers with the same token.
    let mode = std::sync::Arc::new(code_tests::Mode(Approval::PersonsCode, rig.peers.clone()));
    rig.core = Core::open_with(&rig.directory, mode).unwrap();
    let after_restart = replay_pair_result(&mut rig, &begun).await;
    assert_eq!(after_restart["approved"], true);
    assert_eq!(after_restart["deviceToken"], token);
}

#[tokio::test]
async fn windowless_replay_refuses_non_approved_changed_expired_and_revoked_requests() {
    enum Case {
        Unapproved,
        Denied,
        OtherKey,
        OtherDevice,
        Expired,
        Revoked,
    }
    for (seed, case) in [
        (62, Case::Unapproved),
        (63, Case::Denied),
        (64, Case::OtherKey),
        (65, Case::OtherDevice),
        (66, Case::Expired),
        (67, Case::Revoked),
    ] {
        let mut rig = code_tests::Rig::new(Approval::PersonsCode);
        let app = rig.connect(true, false);
        let mut begun = begin_and_prove(&mut rig, &app, seed, &format!("refuse-{seed}"));
        if !matches!(case, Case::Unapproved | Case::Denied) {
            code_tests::decide(&mut rig, &app, &begun.request, Some(&begun.code)).unwrap();
        }
        match case {
            Case::Unapproved => {}
            Case::Denied => {
                rig.call(
                    &app,
                    "device.pair.decide",
                    json!({"requestId": begun.request, "approve": false}),
                )
                .unwrap();
            }
            Case::OtherKey => {
                begun.begin_params["idempotencyKey"] = json!("different-key");
            }
            Case::OtherDevice => {
                let other = STANDARD.encode(code_tests::key(99).verifying_key().to_bytes());
                begun.begin_params["devicePublicKey"] = json!(other);
            }
            Case::Expired => {
                let past = (rig.core.now_unix() + limits::PAIRING_WINDOW_SECONDS as i64 + 1) * 1000;
                rig.core.clock = std::sync::Arc::new(FixedClock(past));
            }
            Case::Revoked => {
                let device_id = code_tests::pair_result(&mut rig, &begun.phone).await["deviceId"]
                    .as_str()
                    .unwrap()
                    .to_owned();
                rig.call(&app, "device.revoke", json!({"deviceId": device_id}))
                    .unwrap();
                // Refused already while the app holds the window.
                let held = rig.call(&begun.phone, "pair.prove", begun.prove_params.clone());
                assert_eq!(code_tests::kind(&held), ErrorKind::Unauthorized);
            }
        }
        rig.core.disconnect(&app).unwrap();
        let again = rig.connect(false, false);
        let begin_err = rig.call(&again, "pair.begin", begun.begin_params);
        assert_eq!(code_tests::kind(&begin_err), ErrorKind::Unauthorized);
        if matches!(case, Case::Unapproved | Case::Denied | Case::Revoked) {
            let prove_err = rig.call(&begun.phone, "pair.prove", begun.prove_params);
            assert_eq!(code_tests::kind(&prove_err), ErrorKind::Unauthorized);
            assert_eq!(
                code_tests::text(&prove_err),
                "Pairing code expired or invalid"
            );
        }
    }
}

#[tokio::test]
async fn repeated_device_pair_start_returns_live_reachability_and_tailnet_change() {
    let mut rig = code_tests::Rig::new(Approval::PersonsCode);
    let app = rig.connect(true, false);
    let start = json!({"idempotencyKey": "start-repeat"});
    let first = rig.call(&app, "device.pair.start", start.clone()).unwrap();
    assert_eq!(first["reachability"]["remote"], false);
    assert!(first.get("tailnetChanged").is_none(), "{first}");
    let window = first["code"].as_str().unwrap().to_owned();

    // Update live reachability and trigger a tailnet change that waits for confirmation.
    let loopback = rig.core.pairing.address.clone();
    rig.core
        .apply_tailnet(
            TailnetUpdate {
                reachability: crate::network::reachable(),
                pair_address: Some("100.64.0.9:7777".parse().unwrap()),
            },
            &loopback,
        )
        .unwrap();
    let phone = rig.connect(false, false);
    code_tests::begin(&mut rig, &phone, &window, "Test phone", 68).unwrap();
    trigger_tailnet_change(&mut rig, &app, "changed.example", 69);

    let windows_before = StorePort::active_pair_windows(&rig.core.store, rig.core.now_unix())
        .unwrap()
        .len();
    let repeated = rig.call(&app, "device.pair.start", start).unwrap();
    let windows_after = StorePort::active_pair_windows(&rig.core.store, rig.core.now_unix())
        .unwrap()
        .len();
    assert_eq!(repeated["code"], first["code"]);
    assert_eq!(windows_after, windows_before);
    assert_eq!(repeated["reachability"]["remote"], true);
    assert_eq!(repeated["tailnetChanged"], true);
    assert_eq!(repeated["tailnetName"], "changed.example");
    assert!(repeated["tailnetPin"].is_string());
}

#[tokio::test]
async fn repeated_tailnet_confirmation_replays_after_another_tailnet_change() {
    let mut rig = code_tests::Rig::new(Approval::PersonsCode);
    let app = rig.connect(true, false);
    let window = rig.open_window(&app);
    let phone = rig.connect(false, false);
    code_tests::begin(&mut rig, &phone, &window, "Test phone", 70).unwrap();

    trigger_tailnet_change(&mut rig, &app, "first.example", 71);
    let shown = rig.call(&app, "device.pair.start", json!({})).unwrap();
    let pin = shown["tailnetPin"].as_str().unwrap().to_owned();
    let confirm = json!({
        "idempotencyKey": "confirm-repeat",
        "confirmTailnet": true,
        "confirmTailnetPin": pin,
    });
    let confirmed = rig
        .call(&app, "device.pair.start", confirm.clone())
        .unwrap();
    assert!(confirmed.get("tailnetChanged").is_none(), "{confirmed}");

    // Another tailnet change occurs: repeating the prior confirmation still replays its result
    // without re-confirming, and a different body with the same key is an idempotency conflict.
    trigger_tailnet_change(&mut rig, &app, "second.example", 72);
    let repeated = rig.call(&app, "device.pair.start", confirm).unwrap();
    assert_eq!(repeated["code"], confirmed["code"]);
    assert_eq!(repeated["tailnetChanged"], true);
    assert_eq!(repeated["tailnetName"], "second.example");
    let pinned = soyeht_store::pairing_nodes::pinned(&rig.core.store)
        .unwrap()
        .unwrap();
    assert_eq!(pinned.tailnet, "first.example");

    let conflict = rig.call(
        &app,
        "device.pair.start",
        json!({
            "idempotencyKey": "confirm-repeat",
            "confirmTailnet": true,
            "confirmTailnetPin": "different-pin",
        }),
    );
    assert_eq!(code_tests::kind(&conflict), ErrorKind::IdempotencyConflict);
}

async fn tailnet_events(rig: &mut code_tests::Rig, connection: &str) -> Vec<Value> {
    rig.notifications(connection)
        .await
        .into_iter()
        .filter(|message| message["method"] == "device.pair_tailnet_changed")
        .map(|message| message["params"].clone())
        .collect()
}

#[tokio::test]
async fn clearing_a_tailnet_change_notifies_open_windows_on_confirm_and_revert() {
    let mut rig = code_tests::Rig::new(Approval::PersonsCode);
    let app = rig.connect(true, false);
    let second = rig.connect(true, false);
    for conn in [&app, &second] {
        rig.call(conn, "events.subscribe", json!({"since":"0"}))
            .unwrap();
    }
    let window = rig.open_window(&app);
    let phone = rig.connect(false, false);
    code_tests::begin(&mut rig, &phone, &window, "Test phone", 73).unwrap();
    rig.notifications(&second).await;

    // Confirming in window 1 clears the banner in window 2.
    trigger_tailnet_change(&mut rig, &app, "first.example", 74);
    assert_eq!(tailnet_events(&mut rig, &second).await.len(), 1);
    rig.call(&app, "device.pair.start", json!({"confirmTailnet": true}))
        .unwrap();
    assert_eq!(
        tailnet_events(&mut rig, &second).await,
        vec![json!({"tailnetChanged": false})]
    );

    // Reverting to the pinned identity clears the banner when a pairing proceeds.
    trigger_tailnet_change(&mut rig, &app, "second.example", 75);
    assert_eq!(tailnet_events(&mut rig, &second).await.len(), 1);
    let pinned =
        crate::test_hooks::fixture_identity("first.example", crate::test_hooks::FIXTURE_NODE_KEY);
    rig.peers.set_identity(Some(pinned));
    let w2 = rig.open_window(&app);
    let phone2 = rig.connect(false, false);
    code_tests::begin(&mut rig, &phone2, &w2, "Test phone", 76).unwrap();
    assert_eq!(
        tailnet_events(&mut rig, &second).await,
        vec![json!({"tailnetChanged": false})]
    );
    // A further pairing with nothing waiting sends no extra clearing event.
    let phone3 = rig.connect(false, false);
    code_tests::begin(&mut rig, &phone3, &w2, "Test phone", 77).unwrap();
    assert!(tailnet_events(&mut rig, &second).await.is_empty());
}

#[tokio::test]
async fn disconnecting_the_window_denies_pending_requests_and_notifies_waiting_devices() {
    let mut rig = code_tests::Rig::new(Approval::PersonsCode);
    let app = rig.connect(true, false);
    let window = rig.open_window(&app);
    let proved = test_device::pair_with(&mut rig, &window, 81, "Waiting phone");
    let code = test_device::code_of(&proved);
    let unproved_conn = rig.connect(false, false);
    let unproved = code_tests::begin(&mut rig, &unproved_conn, &window, "Early phone", 82).unwrap();
    let unproved_id = unproved["requestId"].as_str().unwrap().to_owned();
    rig.notifications(&proved.connection).await;
    rig.notifications(&unproved_conn).await;

    rig.core.disconnect(&app).unwrap();

    let result = code_tests::pair_result(&mut rig, &proved.connection).await;
    assert_eq!(result["requestId"], proved.request);
    assert_eq!(result["approved"], false);
    assert_eq!(result["reason"], "Denied on the computer");
    assert!(rig.notifications(&unproved_conn).await.is_empty());
    assert_eq!(
        rig.core.pending_pair(&proved.request).unwrap().approved,
        Some(false)
    );
    assert_eq!(
        rig.core.pending_pair(&unproved_id).unwrap().approved,
        Some(false)
    );
    let now = rig.core.now_unix();
    assert_eq!(
        rig.core
            .pairing
            .codes
            .check(&proved.request, Some(&code), now),
        Verdict::NoCode
    );
}
