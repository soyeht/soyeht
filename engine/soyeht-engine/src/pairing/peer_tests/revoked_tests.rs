use super::*;
use crate::{
    commit_marks::Mark,
    core_lock::Shared,
    listeners::Origin,
    model, outbox, server,
    test_panes::insert_terminal_pane,
    transport::{self, Reader, Writer},
};
use soyeht_protocol::{event, limits, method};
use std::time::Duration;
use tokio::time::Instant;

/// `connection` hears every event and follows the terminal `pane` from its end.
async fn follow(rig: &mut Rig, connection: &str, pane: &str) {
    rig.call(connection, method::EVENTS_SUBSCRIBE, json!({"since":"0"}))
        .unwrap();
    let from_tail = json!({"paneId":pane,"from":"tail"});
    rig.core
        .stream_request(
            connection,
            json!(2),
            method::PANE_STREAM_SUBSCRIBE,
            &from_tail,
        )
        .unwrap();
}

/// The terminal writes `text`, and the engine sends what it has to send.
fn output(rig: &mut Rig, pane: &str, text: &[u8]) {
    let screen = &mut rig.core.panes.get_mut(pane).unwrap().screen;
    screen
        .append_data_flushed(screen.next_offset(), text.to_vec())
        .unwrap();
    rig.core.pump_streams().unwrap();
}

/// `connection` revokes its device `id`, and the answer is queued as the server queues it.
fn revoke_itself(rig: &mut Rig, connection: &str, id: &str) {
    let result = rig
        .call(connection, method::DEVICE_REVOKE, json!({"deviceId":id}))
        .unwrap();
    // What the engine has to say between the revocation and the answer.
    rig.core.pump_streams().unwrap();
    let answer = model::response(method::DEVICE_REVOKE, json!(7), result).unwrap();
    let outbox = &rig.core.clients[connection].outbox;
    assert!(outbox.send_answer(answer, method::DEVICE_REVOKE, Mark::NONE));
}

/// What the writer of `connection` was given since the last call.
async fn frames(rig: &mut Rig, connection: &str) -> Vec<Frame> {
    let mut held = rig.receivers.iter_mut();
    let (_, receiver) = held.find(|(id, _)| id == connection).unwrap();
    let mut sent = vec![];
    while let Ok(next) = tokio::time::timeout(Duration::from_millis(30), receiver.next()).await {
        match next.unwrap() {
            Some(packet) => sent.push(packet.frame),
            None => break,
        }
    }
    sent
}

fn is_answer(frame: &Frame) -> bool {
    matches!(frame, Frame::Json(bytes)
        if serde_json::from_slice::<Value>(bytes).unwrap()["id"] == 7)
}

/// The terminal output and the names of the events in `frames`.
fn heard(frames: &[Frame]) -> (Vec<u8>, Vec<String>) {
    let (mut text, mut events) = (vec![], vec![]);
    for frame in frames {
        match frame {
            Frame::Terminal { bytes, .. } => text.extend(bytes),
            Frame::Json(bytes) => {
                let value: Value = serde_json::from_slice(bytes).unwrap();
                events.extend(value["method"].as_str().map(str::to_owned));
            }
            Frame::Attachment { .. } => panic!("no attachment was asked for"),
        }
    }
    (text, events)
}

#[tokio::test]
async fn a_device_that_revoked_itself_is_sent_its_answer_and_nothing_else() {
    let (mut rig, app, id, phone) = signed_in(41).await;
    let folder = rig.core.directory.clone();
    let pane = insert_terminal_pane(&mut rig.core, &folder, "shell", false);
    for connection in [&app, &phone] {
        follow(&mut rig, connection, &pane).await;
    }
    output(&mut rig, &pane, b"one ");
    for connection in [&app, &phone] {
        let (text, _) = heard(&frames(&mut rig, connection).await);
        assert_eq!(text, b"one ");
    }

    // Queued for both and written to neither yet.
    output(&mut rig, &pane, b"two ");
    revoke_itself(&mut rig, &phone, &id);
    output(&mut rig, &pane, b"three");
    let path = folder.to_str().unwrap();
    rig.call(
        &app,
        method::WORKSPACE_CREATE,
        json!({"name":"After","path":path}),
    )
    .unwrap();

    let sent = frames(&mut rig, &phone).await;
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert!(is_answer(&sent[0]));
    // The connection of the app, which did not revoke, misses nothing.
    let (text, events) = heard(&frames(&mut rig, &app).await);
    assert_eq!(text, b"two three");
    assert!(events.contains(&event::DEVICE_REVOKED.to_owned()));
    assert!(events.contains(&event::WORKSPACE_CREATED.to_owned()));
}

#[tokio::test]
async fn the_replay_a_device_asked_for_stops_when_it_revokes_itself_and_no_other_does() {
    const TAIL: usize = 2 * 1024 * 1024;
    let (mut rig, app, id, phone) = signed_in(42).await;
    rig.core.background = crate::offload::Background::inline();
    let folder = rig.core.directory.clone();
    let pane = insert_terminal_pane(&mut rig.core, &folder, "shell", false);
    output(&mut rig, &pane, &vec![b'x'; TAIL]);
    for connection in [&app, &phone] {
        follow(&mut rig, connection, &pane).await;
    }
    rig.core.pump_streams().unwrap();
    let position = |rig: &Rig| {
        let subscription = &rig.core.clients[&phone].streams[&pane];
        (subscription.next, subscription.replaying)
    };
    let before = position(&rig);
    assert!(before.0 > 0 && before.1, "the replay is not half-way");

    revoke_itself(&mut rig, &phone, &id);
    let sent = frames(&mut rig, &phone).await;
    assert_eq!(sent.len(), 1, "{sent:?}");
    // Its queue is empty now, which is what a replay waits for.
    let mut replayed = 0;
    for _ in 0..TAIL / limits::TERMINAL_PAYLOAD_BYTES {
        rig.core.apply_background();
        rig.core.pump_streams().unwrap();
        replayed += heard(&frames(&mut rig, &app).await).0.len();
        if replayed == TAIL {
            break;
        }
    }
    assert_eq!(replayed, TAIL);
    assert_eq!(position(&rig), before);
}

#[tokio::test]
async fn what_a_device_that_revoked_itself_still_sends_is_refused_and_changes_nothing() {
    let (mut rig, app, id, phone) = signed_in(43).await;
    let header = soyeht_protocol::attachment::attachment_header(ATTACHMENT).unwrap();
    revoke_itself(&mut rig, &phone, &id);
    let chunk = rig.core.attachment_chunk(&phone, header, b"late");
    let response = rig.core.web_host_response(
        &phone,
        json!({"jsonrpc":"2.0","id":"any","result":{"paneId":"p"}}),
    );
    let hello = rig.call(
        &phone,
        method::HELLO,
        json!({"client":"phone","clientVersion":"1","protocolVersion":1}),
    );
    for refused in [
        chunk.map(|()| json!({})),
        response.map(|()| json!({})),
        hello,
    ] {
        assert_eq!(kind(&refused), ErrorKind::Unauthorized);
        assert_eq!(text(&refused), "Connection closed");
    }
    assert!(!rig.core.clients[&phone].attachments.is_pending());
    // The same frame of a connection that did not revoke is taken.
    rig.core.attachment_chunk(&app, header, b"kept").unwrap();
    assert!(rig.core.clients[&app].attachments.is_pending());
}

const ATTACHMENT: &str = "00112233-4455-4677-8899-aabbccddeeff";

/// A device's connection served as the server serves it, over a socket whose other end is the
/// device, with `QUEUED` events on their way: more than the socket holds, and in the queue the
/// answer goes to, which the writer serves before the terminals'.
struct Served {
    core: Shared,
    _folder: crate::test_paths::Folder,
    connection: String,
    reader: Reader,
    writer: Writer,
    serving: tokio::task::JoinHandle<()>,
}

const QUEUED: usize = 60;

impl Served {
    /// Up to the moment the engine has applied the device's revocation of itself, which the
    /// device sent with more behind it.
    async fn revoked(seed: u8) -> Self {
        let (rig, _app, id, phone) = signed_in(seed).await;
        let signed_in = &rig.core.clients[&phone];
        let (actor, scope) = (signed_in.actor.clone(), signed_in.scope.clone());
        let known: Vec<String> = rig.core.clients.keys().cloned().collect();
        let core = Arc::new(std::sync::Mutex::new(rig.core));
        let (engine, device) = soyeht_platform::local::asynchronous::pair().unwrap();
        let (from_device, to_device) = transport::local(engine);
        let (reader, writer) = transport::local(device);
        // Nothing asks for a catalogue here.
        let (catalog, _) = tokio::sync::mpsc::channel(1);
        let serving = tokio::spawn(server::connection(
            Arc::clone(&core),
            catalog,
            Origin::Network(Peer::new(ListenerKind::Tailnet, phone_address())),
            from_device,
            to_device,
        ));
        let connection = until(&core, |core| {
            core.clients.keys().find(|id| !known.contains(id)).cloned()
        })
        .await;
        {
            let mut core = core.lock().unwrap();
            let client = core.clients.get_mut(&connection).unwrap();
            (client.actor, client.scope) = (actor, scope);
        }
        let mut served = Self {
            core,
            _folder: rig.directory,
            connection,
            reader,
            writer,
            serving,
        };
        for _ in 0..QUEUED {
            let text = "x".repeat(limits::TERMINAL_PAYLOAD_BYTES);
            let event = json!({"method":"queued","text":text});
            let frame = Frame::Json(serde_json::to_vec(&event).unwrap());
            let core = served.core.lock().unwrap();
            assert!(core.clients[&served.connection].outbox.send(frame));
        }
        served
            .request(7, method::DEVICE_REVOKE, json!({"deviceId":id}))
            .await;
        let header = soyeht_protocol::attachment::attachment_header(ATTACHMENT).unwrap();
        let bytes = b"late".to_vec();
        let late = Frame::Attachment { header, bytes };
        served.writer.write(&late).await.unwrap();
        let path = served.core.lock().unwrap().directory.clone();
        let late = json!({"name":"Late","path":path});
        served.request(8, method::WORKSPACE_CREATE, late).await;
        until(&served.core, |core| {
            let device: Option<soyeht_protocol::Device> =
                StorePort::device(&core.store, &id).unwrap();
            device.unwrap().revoked.then_some(())
        })
        .await;
        served
    }

    async fn request(&mut self, id: u64, method: &str, mut params: Value) {
        params["idempotencyKey"] = json!(Uuid::new_v4().to_string());
        let request = json!({"jsonrpc":"2.0","id":id,"method":method,"params":params});
        let frame = Frame::Json(serde_json::to_vec(&request).unwrap());
        self.writer.write(&frame).await.unwrap();
    }

    /// Waits for the engine to let the connection go: nothing the device sent late was applied.
    /// The time passes as soon as nothing else can happen.
    async fn end(self) {
        tokio::time::pause();
        tokio::time::timeout(Duration::from_secs(60), self.serving)
            .await
            .expect("the connection never ended")
            .unwrap();
        let mut core = self.core.lock().unwrap();
        assert!(!core.clients.contains_key(&self.connection));
        let workspaces = core.store.snapshot().unwrap().sections;
        let (_, workspaces) = workspaces
            .into_iter()
            .find(|(name, _)| name == "workspaces")
            .unwrap();
        assert_eq!(workspaces, json!([]));
    }
}

/// What `find` finds in the core, once it does.
async fn until<T>(core: &Shared, find: impl Fn(&Core) -> Option<T>) -> T {
    for _ in 0..2000 {
        if let Some(found) = find(&core.lock().unwrap()) {
            return found;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    panic!("the engine never got there")
}

#[tokio::test]
async fn a_slow_device_reads_what_was_already_written_then_its_answer_then_the_end() {
    let mut served = Served::revoked(44).await;
    let mut sent = vec![];
    while let Some(frame) = served.reader.next().await.unwrap() {
        sent.push(frame);
    }
    assert!(is_answer(sent.last().unwrap()));
    // The queue was cut: only what was in the socket, and the frame being written, came first.
    let (_, events) = heard(&sent);
    assert_eq!(events[0], event::AUTH_CHALLENGE);
    assert_eq!(sent.len(), events.len() + 1);
    assert!((2..QUEUED / 2).contains(&events.len()), "{}", events.len());
    served.end().await;
}

#[tokio::test]
async fn a_device_that_leaves_before_its_answer_ends_the_connection_as_any_other_does() {
    let mut served = Served::revoked(46).await;
    let (_, gone) = soyeht_platform::local::asynchronous::pair().unwrap();
    (served.reader, served.writer) = transport::local(gone);
    served.end().await;
}

#[tokio::test]
async fn only_an_answer_that_was_written_in_time_counts_as_given() {
    for socket_is_full in [false, true] {
        let (engine, _device) = soyeht_platform::local::asynchronous::pair().unwrap();
        let (_, mut writer) = transport::local(engine);
        let large = Frame::Json(vec![b' '; limits::TERMINAL_PAYLOAD_BYTES]);
        let patience = Duration::from_millis(300);
        if socket_is_full {
            while let Ok(Ok(())) = tokio::time::timeout(patience, writer.write(&large)).await {}
            tokio::time::pause();
        }
        let (outbox, receiver) = outbox::channel();
        let asked = Instant::now();
        outbox.close_after_answer(outbox::CloseReason::DeviceRevoked, method::DEVICE_REVOKE);
        assert!(outbox.send_answer(
            Frame::Json(b"{}".to_vec()),
            method::DEVICE_REVOKE,
            Mark::NONE
        ));
        let reason = crate::frames::write_frames(receiver, writer, None).await;
        assert_eq!(reason, outbox::CloseReason::DeviceRevoked);
        assert_eq!(outbox.has_answered_last(), !socket_is_full);
        assert_eq!(asked.elapsed() >= Duration::from_secs(5), socket_is_full);
    }
}

#[tokio::test]
async fn a_device_that_never_reads_its_answer_loses_the_connection_at_the_deadline() {
    let served = Served::revoked(45).await;
    let asked = Instant::now();
    served.end().await;
    assert!(asked.elapsed() <= Duration::from_secs(6), "{asked:?}");
}
