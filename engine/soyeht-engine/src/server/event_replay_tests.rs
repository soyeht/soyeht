use super::{handshake_tests::connect_local, *};
use crate::{ports::StorePort, test_paths};
use serde_json::json;
use soyeht_protocol::{event, frame::Frame, limits, method};
use std::{sync::Mutex, time::Duration};

const WAIT: Duration = Duration::from_secs(30);

async fn next_json(reader: &mut transport::Reader) -> Value {
    let frame = tokio::time::timeout(WAIT, reader.next())
        .await
        .unwrap()
        .unwrap()
        .expect("connection closed during replay");
    let Frame::Json(bytes) = frame else {
        panic!("expected json frame");
    };
    serde_json::from_slice(&bytes).unwrap()
}

async fn send_json(writer: &mut transport::Writer, value: &Value) {
    let bytes = serde_json::to_vec(value).unwrap();
    writer.write(&Frame::Json(bytes)).await.unwrap();
}

async fn start_client(core: &Shared) -> (transport::Reader, transport::Writer) {
    let (mut reader, mut writer, _task) = connect_local(Arc::clone(core));
    let _challenge = next_json(&mut reader).await;
    let hello = json!({"jsonrpc":"2.0","id":1,"method":method::HELLO,"params":{"client":"test","clientVersion":"1","protocolVersion":1}});
    send_json(&mut writer, &hello).await;
    let _welcome = next_json(&mut reader).await;
    (reader, writer)
}

async fn subscribe(writer: &mut transport::Writer, id: u64, since: &str) {
    let params = json!({"since": since});
    let request =
        json!({"jsonrpc":"2.0","id":id,"method":method::EVENTS_SUBSCRIBE,"params":params});
    send_json(writer, &request).await;
}

async fn collect_until_reply(reader: &mut transport::Reader, reply_id: u64) -> (Vec<u64>, u64) {
    let mut ids = Vec::new();
    loop {
        let msg = next_json(reader).await;
        if msg["id"] == reply_id {
            assert!(msg.get("error").is_none(), "{msg}");
            return (
                ids,
                msg["result"]["through"].as_str().unwrap().parse().unwrap(),
            );
        }
        ids.push(msg["params"]["eventId"].as_str().unwrap().parse().unwrap());
    }
}

/// An engine with more events than a connection may have queued, and how many.
fn engine_with_a_backlog(name: &str) -> (Shared, u64, test_paths::Folder) {
    let folder = test_paths::scratch_folder(name);
    let mut core = Core::open(&folder).unwrap();
    let body = "x".repeat(limits::TERMINAL_PAYLOAD_BYTES);
    let seeded = (limits::CONNECTION_QUEUE_BYTES / limits::TERMINAL_PAYLOAD_BYTES) + 20;
    let workspace = |n| json!({"workspaceId": format!("ws-{n}"), "name": "test", "path": "/tmp", "layout": {"panes": [], "pad": body}});
    let created = |n| {
        (
            event::WORKSPACE_CREATED.into(),
            json!({"workspace": workspace(n)}),
        )
    };
    StorePort::mutate(&mut core.store, "test", "seed", "seed", |_| {
        Ok((json!({}), (0..seeded).map(created).collect()))
    })
    .unwrap();
    let last = core.store.replay(0).unwrap().0;
    (Arc::new(Mutex::new(core)), last, folder)
}

fn restarted(core: &Shared) {
    let mut core = core.lock().unwrap();
    core.system_event(event::ENGINE_RESTARTED, json!({"generation": 999}))
        .unwrap();
}

#[tokio::test]
async fn a_long_absence_is_replayed_in_order_and_live_events_follow() {
    let (core, last, _folder) = engine_with_a_backlog("event-replay-pace");
    let (mut reader, mut writer) = start_client(&core).await;
    subscribe(&mut writer, 2, "0").await;
    let (seen, through) = collect_until_reply(&mut reader, 2).await;
    assert_eq!(through, last);
    assert_eq!(seen, (1..=last).collect::<Vec<u64>>());
    restarted(&core);
    let live = next_json(&mut reader).await;
    assert_eq!(live["params"]["eventId"], (last + 1).to_string());
}

#[tokio::test]
async fn an_event_during_the_replay_of_a_second_subscription_arrives_once_in_its_place() {
    let (core, last, _folder) = engine_with_a_backlog("event-replay-second");
    let (mut reader, mut writer) = start_client(&core).await;
    subscribe(&mut writer, 2, &last.to_string()).await;
    assert_eq!(next_json(&mut reader).await["id"], 2);
    subscribe(&mut writer, 3, "0").await;
    let first = next_json(&mut reader).await;
    assert_eq!(first["params"]["eventId"], "1");
    // Most of the backlog still waits for this reader.
    restarted(&core);
    let (rest, through) = collect_until_reply(&mut reader, 3).await;
    assert_eq!(through, last + 1);
    assert_eq!(rest, (2..=through).collect::<Vec<u64>>());
}

#[tokio::test]
async fn small_events_subscribe_queues_reply_before_later_live_events() {
    let folder = test_paths::scratch_folder("event-replay-small-order");
    let mut core = Core::open(&folder).unwrap();
    let (tx, mut rx) = outbox::channel_of(core.marks().clone());
    let conn = core.connect(true, true, tx).unwrap();
    let hello = json!({"jsonrpc":"2.0","id":1,"method":method::HELLO,"params":{"client":"test","clientVersion":"1","protocolVersion":1}});
    core.dispatch(&conn, hello).unwrap();
    let _challenge = rx.next().await.unwrap();
    let sub =
        json!({"jsonrpc":"2.0","id":2,"method":method::EVENTS_SUBSCRIBE,"params":{"since":"1"}});
    assert!(matches!(
        core.dispatch(&conn, sub).unwrap(),
        Outcome::Queued
    ));
    core.system_event(event::ENGINE_RESTARTED, json!({"generation": 7}))
        .unwrap();
    let Frame::Json(first) = rx.next().await.unwrap().unwrap().frame else {
        panic!()
    };
    let Frame::Json(second) = rx.next().await.unwrap().unwrap().frame else {
        panic!()
    };
    assert_eq!(serde_json::from_slice::<Value>(&first).unwrap()["id"], 2);
    assert_eq!(
        serde_json::from_slice::<Value>(&second).unwrap()["method"],
        event::ENGINE_RESTARTED
    );
}

#[tokio::test]
async fn a_client_that_missed_nothing_gets_no_old_event_however_full_its_queue_is() {
    let folder = test_paths::scratch_folder("event-replay-nothing-missed");
    let mut core = Core::open(&folder).unwrap();
    let (last, _) = core.store.replay(0).unwrap();
    let (tx, _rx) = outbox::channel_of(core.marks().clone());
    let conn = core.connect(true, true, tx.clone()).unwrap();
    let hello = json!({"jsonrpc":"2.0","id":1,"method":method::HELLO,"params":{"client":"test","clientVersion":"1","protocolVersion":1}});
    core.dispatch(&conn, hello).unwrap();
    assert!(tx.send(Frame::Json(vec![b' '; crate::replay::ROOM_LEVEL])));
    let params = json!({"since": last.to_string()});
    let sub = json!({"jsonrpc":"2.0","id":2,"method":method::EVENTS_SUBSCRIBE,"params":params});
    assert!(matches!(
        core.dispatch(&conn, sub).unwrap(),
        Outcome::Queued
    ));
}

#[tokio::test]
async fn a_replay_whose_answer_cannot_be_queued_fails() {
    let folder = test_paths::scratch_folder("event-replay-final-fail");
    let mut core = Core::open(&folder).unwrap();
    let (_, initial) = core.store.replay(0).unwrap();
    assert!(!initial.is_empty());
    let (tx, mut rx) = outbox::channel_of(core.marks().clone());
    let conn = core.connect(true, true, tx.clone()).unwrap();
    let _challenge = rx.next().await.unwrap();
    let count = initial.len();
    tokio::spawn(async move {
        let mut last = None;
        for _ in 0..count {
            if let Some(mut prior) = last.replace(rx.next().await.unwrap().unwrap()) {
                prior.written();
            }
        }
        drop(rx);
        if let Some(mut final_page) = last {
            final_page.written();
        }
    });
    let core = Arc::new(Mutex::new(core));
    let replay = Outcome::EventReplay {
        first: initial,
        subscription_id: "sub".into(),
    };
    let (outcome, _) =
        event_replay::resolve(&core, &conn, &tx, &json!(2), Ok(replay), Mark::NONE).await;
    assert!(matches!(outcome, Err(Error::ConnectionClosed)));
}

#[tokio::test]
async fn a_client_that_reads_too_slowly_is_told_why_it_is_disconnected() {
    let folder = test_paths::scratch_folder("slow-consumer-close");
    let core = Arc::new(Mutex::new(Core::open(&folder).unwrap()));
    let (mut reader, mut writer) = start_client(&core).await;
    let (marks, outbox) = {
        let state = core.lock().unwrap();
        let client = state.clients.values().next().unwrap();
        (state.marks().clone(), client.outbox.clone())
    };
    // What waits for the disk is not written: the queue fills.
    marks.lag();
    marks.commit_undurable();
    let chunk = Frame::Json(vec![b' '; limits::TERMINAL_PAYLOAD_BYTES]);
    while outbox.has_room_for(
        limits::TERMINAL_PAYLOAD_BYTES + 5,
        limits::CONNECTION_QUEUE_BYTES,
    ) {
        assert!(outbox.send(chunk.clone()));
    }
    let left = limits::CONNECTION_QUEUE_BYTES - outbox.queued();
    assert!(left <= 10 || outbox.send(Frame::Json(vec![b' '; left - 10])));
    let status = json!({"jsonrpc":"2.0","id":2,"method":method::ENGINE_STATUS,"params":{}});
    send_json(&mut writer, &status).await;
    let told = next_json(&mut reader).await;
    assert_eq!(told["id"], Value::Null);
    assert_eq!(told["error"]["data"]["kind"], "slow_consumer");
}
