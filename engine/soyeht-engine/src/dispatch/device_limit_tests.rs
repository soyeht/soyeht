//! Device connection limits (closed connections excluded) and offloaded directory checks.

use super::*;
use crate::{
    outbox::{self, CloseReason},
    test_panes, test_paths,
};
use ed25519_dalek::SigningKey;
use soyeht_protocol::{ErrorKind, PaneMode};

const DEVICE_ID: &str = "device-limit-1";
const DEVICE_TOKEN: &str = "device-limit-token";

fn seed_device(core: &mut Core, signing: &SigningKey) {
    let public = signing.verifying_key().to_bytes();
    let hash = auth::token_hash(DEVICE_TOKEN);
    core.store
        .mutate("test", "seed-device", "seed-device", |change| {
            change.open_pair_window(DEVICE_ID, i64::MAX, 0)?;
            change.consume_pair_window_and_insert_device(
                DEVICE_ID,
                DEVICE_ID,
                &json!({
                    "deviceId": DEVICE_ID,
                    "name": "Phone",
                    "fingerprint": "fp",
                    "revoked": false,
                }),
                &public,
                &hash,
            )?;
            Ok((json!({}), vec![]))
        })
        .unwrap();
}

fn device_hello(core: &mut Core, signing: &SigningKey) -> Result<(String, Value)> {
    let (outbox, _rx) = outbox::channel();
    let conn = core.connect(false, false, outbox)?;
    let nonce = core.clients[&conn].nonce;
    let client_nonce = [4_u8; 32];
    let proof = auth::sign(
        signing,
        &auth::hello_bytes(&nonce, &client_nonce, &core.store.db_id, DEVICE_TOKEN),
    );
    let params = json!({
        "client": "ios",
        "clientVersion": "1",
        "protocolVersion": limits::PROTOCOL_VERSION,
        "deviceToken": DEVICE_TOKEN,
        "clientNonce": STANDARD.encode(client_nonce),
        "proof": proof,
    });
    let welcome = core.hello(&conn, &params)?;
    Ok((conn, welcome))
}

#[test]
fn closed_connections_do_not_count_against_the_device_connection_limit() {
    let folder = test_paths::scratch_folder("device-limit");
    let mut core = Core::open(&folder).unwrap();
    let signing = SigningKey::from_bytes(&[11_u8; 32]);
    seed_device(&mut core, &signing);

    let mut open = Vec::new();
    for _ in 0..limits::DEVICE_CONNECTIONS {
        open.push(device_hello(&mut core, &signing).unwrap().0);
    }
    let refused = device_hello(&mut core, &signing).unwrap_err();
    assert_eq!(errors::kind(&refused), ErrorKind::ConnectionLimitReached);

    // A connection already closed (before disconnect cleanup) frees its slot.
    core.clients[&open[0]].outbox.close(CloseReason::PeerClosed);
    assert!(device_hello(&mut core, &signing).is_ok());
}

fn expect_offloaded_invalid(core: &mut Core, local: &str, request: Value) {
    let outcome = core.dispatch(local, request).unwrap();
    let Outcome::Offload(offload) = outcome else {
        panic!("expected directory check to offload");
    };
    let Err(error) = offload.run_inline(core) else {
        panic!("expected invalid params from missing directory");
    };
    assert_eq!(errors::kind(&error), ErrorKind::InvalidParams);
}

#[test]
fn workspace_create_and_pane_create_offload_directory_checks() {
    let (mut core, directory) = test_panes::core_with_workspace("workspace");
    let _folder = test_paths::Folder::new(directory);
    let local = test_panes::connect_as(&mut core, Role::HumanLocal, None);
    let missing = test_paths::rooted_text(&format!("/nonexistent-soyeht-dir-{}", Uuid::new_v4()));

    let ws_req = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": method::WORKSPACE_CREATE,
        "params": {
            "name": "Missing",
            "path": missing,
            "idempotencyKey": Uuid::new_v4().to_string(),
        },
    });
    expect_offloaded_invalid(&mut core, &local, ws_req);

    let pane_req = json!({
        "jsonrpc": "2.0",
        "id": 2,
        "method": method::PANE_CREATE,
        "params": {
            "workspaceId": "workspace",
            "mode": PaneMode::Terminal,
            "cwd": missing,
            "idempotencyKey": Uuid::new_v4().to_string(),
        },
    });
    expect_offloaded_invalid(&mut core, &local, pane_req);
}
