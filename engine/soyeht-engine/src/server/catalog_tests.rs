//! The catalogue worker does not hold the other requests of a connection.

use super::*;
use std::{future::Future, time::Duration};
use tokio::{io::AsyncWriteExt, sync::oneshot};

/// Only ends a test that would hang. Nothing is asserted about how long `work` takes.
const HANG: Duration = Duration::from_secs(60);

async fn or_hang<T>(what: &str, work: impl Future<Output = T>) -> T {
    tokio::time::timeout(HANG, work)
        .await
        .unwrap_or_else(|_| panic!("{what} never came"))
}

#[tokio::test]
async fn a_blocked_catalog_worker_does_not_hold_the_next_rpc_on_the_same_socket() {
    let directory = std::env::temp_dir().join(format!("soyeht-catalog-{}", uuid::Uuid::new_v4()));
    let mut state = Core::open(&directory).unwrap();
    let (outbox, mut replies) = outbox::channel();
    let connection = state.connect(true, false, outbox.clone()).unwrap();
    state
        .dispatch(
            &connection,
            serde_json::json!({
                "jsonrpc":"2.0", "id":0, "method":"hello",
                "params":{"client":"catalog-test","clientVersion":"1","protocolVersion":1}
            }),
        )
        .unwrap();
    let core = Arc::new(std::sync::Mutex::new(state));
    let (catalog_tx, mut catalog_rx) = mpsc::channel::<CatalogJob>(CATALOG_QUEUE_CAPACITY);
    // A worker that takes the job and is held until the test opens the gate.
    let (taken, job_taken) = oneshot::channel();
    let (gate, opened) = oneshot::channel::<()>();
    let worker = tokio::spawn(async move {
        let job = catalog_rx.recv().await.unwrap();
        taken.send(()).unwrap();
        opened.await.unwrap();
        job.method
    });
    let (server, mut client) = soyeht_platform::local::asynchronous::pair().unwrap();
    let (mut reader, _) = transport::local(server);
    let task = tokio::spawn({
        let core = Arc::clone(&core);
        let connection = connection.clone();
        let reading = crate::frames::Reading::new(None);
        async move {
            read_requests(
                core,
                &catalog_tx,
                &connection,
                &outbox,
                &mut reader,
                reading,
            )
            .await
        }
    });
    for (id, method) in [(1, "harness.list"), (2, "engine.status")] {
        let mut bytes = Vec::new();
        Frame::Json(
            serde_json::to_vec(&serde_json::json!({
                "jsonrpc":"2.0", "id":id, "method":method, "params":{}
            }))
            .unwrap(),
        )
        .write_to(&mut bytes)
        .unwrap();
        client.write_all(&bytes).await.unwrap();
    }
    or_hang("the worker's job", job_taken).await.unwrap();
    let response = or_hang("the answer of the second request", async {
        loop {
            let packet = replies.next().await.unwrap().unwrap();
            if let Frame::Json(bytes) = packet.frame {
                let value: Value = serde_json::from_slice(&bytes).unwrap();
                if value["id"] == 2 {
                    break value;
                }
            }
        }
    })
    .await;
    assert!(response["result"]["generation"].is_number());
    // The answer came while the worker was held, which is the whole claim: no time is compared.
    assert!(!worker.is_finished());
    gate.send(()).unwrap();
    assert_eq!(worker.await.unwrap(), "harness.list");
    task.abort();
    // The aborted task still owns a handle to the core until it has been dropped.
    let _ = task.await;
    crate::test_paths::remove_after(core, directory);
}
