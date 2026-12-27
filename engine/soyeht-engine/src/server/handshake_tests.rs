//! Unauthenticated connections: single handshake deadline and close on non-hello requests.

use super::*;
use crate::{agents::sender_line::PeerProcess, test_paths};
use serde_json::json;
use soyeht_protocol::ErrorKind;
use soyeht_protocol::method;
use std::{sync::Mutex, time::Duration};

/// An app connected to `core` over a local socket that has said nothing yet.
pub(super) fn connect_local(
    core: Shared,
) -> (
    transport::Reader,
    transport::Writer,
    tokio::task::JoinHandle<()>,
) {
    let (engine, app) = soyeht_platform::local::asynchronous::pair().unwrap();
    let (from_app, to_app) = transport::local(engine);
    let (reader, writer) = transport::local(app);
    let (catalog, _) = mpsc::channel(1);
    let origin = Origin::Local {
        signed_ui: false,
        process: PeerProcess::Unnamed,
    };
    let task = tokio::spawn(connection(core, catalog, origin, from_app, to_app));
    (reader, writer, task)
}

async fn open_local_connection() -> (
    test_paths::Folder,
    transport::Reader,
    transport::Writer,
    tokio::task::JoinHandle<()>,
) {
    let folder = test_paths::scratch_folder("handshake-rules");
    let core = Arc::new(Mutex::new(Core::open(&folder).unwrap()));
    let (reader, writer, task) = connect_local(core);
    (folder, reader, writer, task)
}

#[tokio::test]
async fn unauthenticated_non_hello_request_is_refused_and_closes_connection() {
    let (_folder, mut reader, mut writer, task) = open_local_connection().await;
    // First frame is auth.challenge.
    let _challenge = reader.next().await.unwrap().unwrap();

    let req = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": method::ENGINE_STATUS,
        "params": {},
    });
    writer
        .write(&Frame::Json(serde_json::to_vec(&req).unwrap()))
        .await
        .unwrap();

    let Frame::Json(bytes) = tokio::time::timeout(Duration::from_secs(2), reader.next())
        .await
        .expect("refusal timed out")
        .unwrap()
        .expect("missing refusal frame")
    else {
        panic!("expected JSON refusal");
    };
    let reply: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(
        reply["error"]["data"]["kind"],
        errors::wire_name(&ErrorKind::Unauthorized)
    );

    let after = tokio::time::timeout(Duration::from_millis(500), reader.next())
        .await
        .expect("connection stayed open after unauthenticated request")
        .unwrap();
    assert!(after.is_none(), "expected EOF after refusal, got {after:?}");
    task.await.unwrap();
}
