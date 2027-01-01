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

fn test_job(method: &str, params: Value, id: u64, outbox: Outbox) -> CatalogJob {
    CatalogJob {
        method: method.into(),
        params,
        request_id: serde_json::json!(id),
        outbox,
        operation: OperationTimer::start_with(
            "test",
            logged_method(method),
            None,
            chrono::Utc::now(),
            std::time::Instant::now(),
            |_| {},
        ),
    }
}

async fn next_json(replies: &mut outbox::Receiver, limit: Duration) -> Value {
    let packet = tokio::time::timeout(limit, replies.next())
        .await
        .expect("catalogue reply timed out")
        .unwrap()
        .unwrap();
    let Frame::Json(bytes) = packet.frame else {
        panic!("expected json reply");
    };
    serde_json::from_slice(&bytes).unwrap()
}

async fn send_job(
    tx: &mpsc::Sender<CatalogJob>,
    method: &str,
    params: Value,
    id: u64,
    out: &Outbox,
) {
    tx.send(test_job(method, params, id, out.clone()))
        .await
        .unwrap();
}

#[tokio::test]
async fn catalog_worker_bounds_hung_disk_reads() {
    use crate::agents::catalog::PreparedCatalog;
    use std::sync::atomic::{AtomicUsize, Ordering};

    let directory = std::env::temp_dir().join(format!("soyeht-cat-hung-{}", uuid::Uuid::new_v4()));
    let core = Arc::new(std::sync::Mutex::new(Core::open(&directory).unwrap()));
    let (tx, rx) = mpsc::channel::<CatalogJob>(CATALOG_QUEUE_CAPACITY);
    let gate = crate::test_panes::Gate::new("catalog");
    let starts = Arc::new(AtomicUsize::new(0));
    let (arrived_tx, arrived_rx) = oneshot::channel::<()>();
    let (done_tx, done_rx) = oneshot::channel::<()>();
    let arrived = Arc::new(std::sync::Mutex::new(Some(arrived_tx)));
    let done = Arc::new(std::sync::Mutex::new(Some(done_tx)));
    let prepare_gate = gate.clone();
    let prepare_starts = Arc::clone(&starts);
    let worker = tokio::spawn(catalog::catalog_worker_with(
        Arc::clone(&core),
        rx,
        Duration::from_secs(2),
        Arc::new(move |_, method, _, _| {
            if method == "harness.list" {
                let count = prepare_starts.fetch_add(1, Ordering::SeqCst);
                if count == 0 {
                    if let Some(tx) = arrived.lock().unwrap().take() {
                        let _ = tx.send(());
                    }
                    prepare_gate.wait();
                    if let Some(tx) = done.lock().unwrap().take() {
                        let _ = tx.send(());
                    }
                }
                return Ok(PreparedCatalog::Harness {
                    entries: Vec::new(),
                    issue: None,
                });
            }
            Ok(PreparedCatalog::Model {
                harness: "registry.claude-acp".into(),
                prepared: None,
            })
        }),
    ));
    let (outbox, mut replies) = outbox::channel();
    let empty = serde_json::json!({});
    let model = serde_json::json!({"harness":"registry.claude-acp"});
    send_job(&tx, "harness.list", empty.clone(), 1, &outbox).await;
    send_job(&tx, "model.list", model, 2, &outbox).await;
    or_hang("hung scan start", arrived_rx).await.unwrap();
    send_job(&tx, "harness.list", empty.clone(), 5, &outbox).await;

    // A list of another agent does not wait for it, and the same one shares its answer.
    let fast = next_json(&mut replies, HANG).await;
    assert_eq!(fast["id"], 2);
    assert_eq!(fast["result"]["source"], "not_probed", "{fast}");
    for id in [1, 5] {
        let late = next_json(&mut replies, HANG).await;
        assert_eq!(late["id"], id);
        assert_eq!(late["error"]["data"]["kind"], "internal_error", "{late}");
    }

    let shown_otherwise = serde_json::json!({"limit":32});
    send_job(&tx, "harness.list", shown_otherwise, 3, &outbox).await;
    let third = next_json(&mut replies, HANG).await;
    assert_eq!(third["id"], 3);
    assert_eq!(third["error"]["data"]["kind"], "slow_consumer", "{third}");
    assert_eq!(starts.load(Ordering::SeqCst), 1);

    gate.open();
    or_hang("hung scan exit", done_rx).await.unwrap();
    // The thread that read it may not have ended yet.
    let fourth = or_hang("a list after the hung one", async {
        loop {
            send_job(&tx, "harness.list", empty.clone(), 4, &outbox).await;
            let reply = next_json(&mut replies, HANG).await;
            if reply["error"]["data"]["kind"] != "slow_consumer" {
                break reply;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await;
    assert_eq!(fourth["id"], 4);
    assert_eq!(fourth["result"]["items"], serde_json::json!([]), "{fourth}");
    assert_eq!(starts.load(Ordering::SeqCst), 2);

    drop(tx);
    or_hang("catalog worker exit", worker).await.unwrap();
    crate::test_paths::remove_after(core, directory);
}
