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
    assert!(error.to_string().contains("not there any more"), "{error}");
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

fn connect_chief(core: &mut Core, pane_id: &str) -> String {
    let conn = test_panes::connect_as(core, Role::Chief, None);
    let client = core.clients.get_mut(&conn).unwrap();
    client.scope = format!("agent:{pane_id}");
    client.actor.as_mut().unwrap().pane_id = Some(pane_id.into());
    conn
}

fn open_terminal_req(id: u64, key: &str) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "method": method::AGENT_PANE_OPEN,
        "params": {
            "mode": "terminal",
            "idempotencyKey": key,
        },
    })
}

fn expect_offload(core: &mut Core, conn: &str, request: Value) -> crate::offload::Offload {
    let Outcome::Offload(offload) = core.dispatch(conn, request).unwrap() else {
        panic!("expected directory check to offload");
    };
    offload
}

fn expect_offload_err(offload: crate::offload::Offload, core: &mut Core, kind: ErrorKind) {
    let Err(error) = offload.run_inline(core) else {
        panic!("expected error {kind:?}");
    };
    assert_eq!(errors::kind(&error), kind);
}

#[test]
fn the_folder_of_a_chiefs_terminal_is_looked_at_off_the_lock_and_the_request_judged_again() {
    let (mut core, directory) = test_panes::core_with_workspace("workspace");
    let _folder = test_paths::Folder::new(directory.clone());
    test_panes::insert_agent_pane(&mut core, &directory, "chief", "workspace");
    let chief = connect_chief(&mut core, "chief");

    // Repeated idempotency key while offloaded returns the stored reply without a second pane.
    let first = expect_offload(&mut core, &chief, open_terminal_req(1, "same-key"));
    let second = expect_offload(&mut core, &chief, open_terminal_req(2, "same-key"));
    let Outcome::Reply(reply_one) = first.run_inline(&mut core).unwrap() else {
        panic!("expected reply");
    };
    let Outcome::Reply(reply_two) = second.run_inline(&mut core).unwrap() else {
        panic!("expected repeated reply");
    };
    assert_eq!(reply_one, reply_two);
    assert_eq!(core.panes.len(), 2);

    // Workspace closed while offloaded fails with NotFound.
    let closing = expect_offload(&mut core, &chief, open_terminal_req(4, "ws-closed"));
    core.store
        .mutate("test", "close-ws", "close-ws", |tx| {
            tx.close_workspace("workspace")?;
            Ok((json!({}), vec![]))
        })
        .unwrap();
    expect_offload_err(closing, &mut core, ErrorKind::NotFound);

    // Chief pane closed while offloaded revokes the caller's rights.
    let (mut core2, directory2) = test_panes::core_with_workspace("ws2");
    let _folder2 = test_paths::Folder::new(directory2.clone());
    test_panes::insert_agent_pane(&mut core2, &directory2, "chief2", "ws2");
    let chief2 = connect_chief(&mut core2, "chief2");
    let revoked = expect_offload(&mut core2, &chief2, open_terminal_req(5, "chief-closed"));
    core2.panes.get_mut("chief2").unwrap().stored.closed = true;
    expect_offload_err(revoked, &mut core2, ErrorKind::Unauthorized);
}
