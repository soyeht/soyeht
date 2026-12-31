use super::*;
use soyeht_protocol::{
    AvatarListParams, AvatarPackageReadParams, attachment::attachment_frames, frame::write_json,
};
use std::io::{Cursor, Write};

/// A writer that says, when a request has been written, that it is waiting for its answer.
struct Written(mpsc::Sender<()>);

impl Write for Written {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.0.send(()).map_err(std::io::Error::other)
    }
}

fn read_request() -> Request {
    Request::AvatarPackageRead(AvatarPackageReadParams {
        avatar_id: "a1".into(),
        package_hash: "h".repeat(64),
        path: "base.png".into(),
        offset: "0".into(),
        length: "3".into(),
    })
}

/// The frames of `bytes` and the answer `id` that names them, as an engine writes them.
fn attachment_answer(id: u64, bytes: &[u8], frames: bool) -> Vec<u8> {
    let reference = AttachmentRef {
        attachment_id: uuid::Uuid::new_v4().to_string(),
        mime_type: "image/png".into(),
        name: "base.png".into(),
        bytes: bytes.len().to_string(),
    };
    let mut wire = Vec::new();
    for frame in attachment_frames(&reference, bytes)
        .unwrap()
        .iter()
        .filter(|_| frames)
    {
        frame.write_to(&mut wire).unwrap();
    }
    wire.extend(plain_answer(id, serde_json::json!({"data": reference})));
    wire
}

/// An answer that names no attachment.
fn plain_answer(id: u64, result: Value) -> Vec<u8> {
    let mut wire = Vec::new();
    write_json(
        &mut wire,
        &serde_json::json!({"jsonrpc": "2.0", "id": id, "result": result}),
    )
    .unwrap();
    wire
}

/// A router that accepts the session, over `rpc`, telling the window by `events`.
fn router_of(rpc: Arc<Rpc>, events: async_channel::Sender<Event>, moves: Arc<Inbox>) -> Router {
    Router {
        accepted: Arc::new(AtomicBool::new(true)),
        early_commands: Arc::new(Mutex::new(None)),
        rpc,
        assembly: Arc::new(Mutex::new(SnapshotAssembler::default())),
        cursor: Arc::new(AtomicU64::new(0)),
        events,
        streams: TerminalStreams::default(),
        attachments: ResponseAttachments::default(),
        host: None,
        moves,
    }
}

/// The download is request 1; `plain` calls request 2, a plain one, before the engine answers.
/// What the two callers got: the download, and the plain call when there was one.
type Served = (Result<(Value, Vec<u8>)>, Option<Result<Value>>);

fn serve(wire: Vec<u8>, plain: bool) -> Served {
    let (signal, written) = mpsc::channel();
    let rpc = Arc::new(Rpc::new(Box::new(Written(signal)), Arc::new(|| {}), 1));
    let download = {
        let rpc = Arc::clone(&rpc);
        std::thread::spawn(move || rpc.call_download(&read_request()))
    };
    written.recv().unwrap();
    let other = plain.then(|| {
        let rpc = Arc::clone(&rpc);
        std::thread::spawn(move || rpc.call(&Request::AvatarList(AvatarListParams {})))
    });
    if plain {
        written.recv().unwrap();
    }
    let (events, _inbox) = async_channel::unbounded();
    let router = router_of(rpc, events, Arc::default());
    assert!(matches!(router.run(Cursor::new(wire)), Error::Disconnected));
    (
        download.join().unwrap(),
        other.map(|call| call.join().unwrap()),
    )
}

#[test]
fn a_plain_answer_between_the_frames_and_their_answer_takes_nothing_from_the_download() {
    // What the engine's writer does: the control queue first, so the answer of the second request
    // comes between the frames of the first and its answer.
    let (download, other) = serve(interleaved(&[7, 8, 9]), true);
    assert_eq!(download.unwrap().1, [7, 8, 9]);
    assert!(other.unwrap().is_ok());
}

/// The frames of an attachment, the answer of request 2 (plain) and then the answer of request 1.
fn interleaved(bytes: &[u8]) -> Vec<u8> {
    let whole = attachment_answer(1, bytes, true);
    // The answer of request 1 is the last JSON frame: find where the frames end by reading them.
    let mut at = 0;
    let mut last_start = 0;
    while at < whole.len() {
        last_start = at;
        let length = u32::from_be_bytes(whole[at + 1..at + 5].try_into().unwrap()) as usize;
        at += 5 + length;
    }
    let mut wire = whole[..last_start].to_vec();
    wire.extend(plain_answer(
        2,
        serde_json::json!({"avatars": [], "bindings": []}),
    ));
    wire.extend(&whole[last_start..]);
    wire
}

#[test]
fn an_answer_whose_attachment_never_came_fails_the_call_and_not_the_connection() {
    let (download, _) = serve(attachment_answer(1, &[1, 2, 3], false), false);
    assert!(download.is_err());
}

/// A router over a connection, what its carrier's inbox holds and what its window hears.
fn move_router() -> (Router, Arc<Inbox>, async_channel::Receiver<Event>) {
    let (signal, _written) = mpsc::channel();
    let moves = Arc::new(Inbox::default());
    let (events, window) = async_channel::unbounded();
    let rpc = Arc::new(Rpc::new(Box::new(Written(signal)), Arc::new(|| {}), 1));
    (router_of(rpc, events, Arc::clone(&moves)), moves, window)
}

/// The `move.updated` of a commit, as the engine numbers it.
fn committed() -> Value {
    serde_json::json!({
        "eventId": "7", "at": "2026-12-17T10:00:00Z", "moveId": "m1", "side": "source",
        "state": "committed", "commitSeq": "3",
    })
}

#[test]
fn a_move_update_reaches_the_carriers_inbox_and_goes_on_to_the_window() {
    let (mut router, moves, window) = move_router();
    router.notification("move.updated", committed()).unwrap();
    let held = moves.next("m1", Duration::from_millis(1)).unwrap();
    assert_eq!(held.commit_seq.as_deref(), Some("3"));
    assert!(moves.next("m2", Duration::from_millis(1)).is_none());
    assert!(matches!(
        window.try_recv(),
        Ok(Event::Notification {
            name: EventName::MoveUpdated,
            ..
        })
    ));
}

#[test]
fn a_replayed_move_update_reaches_neither_the_inbox_nor_the_window_twice() {
    let (mut router, moves, window) = move_router();
    router.notification("move.updated", committed()).unwrap();
    router.notification("move.updated", committed()).unwrap();
    assert!(moves.next("m1", Duration::from_millis(1)).is_some());
    assert!(
        moves.next("m1", Duration::from_millis(1)).is_none(),
        "the replay is the same event"
    );
    assert!(window.try_recv().is_ok());
    assert!(window.try_recv().is_err(), "the window hears it once");
}

fn snapshot_part(index: usize, of: usize) -> Value {
    let method = serde_json::to_value(EventName::StateSnapshotPart).unwrap();
    serde_json::json!({
        "jsonrpc": "2.0",
        "method": method,
        "params": {
            "snapshotId": "s1",
            "index": index,
            "of": of,
            "section": "workspaces",
            "data": [],
        }
    })
}

/// The outcome of `request`, whose answer may take 400 ms, and whether the connection is lost. The
/// engine's end sends `parts` parts of a snapshot, one each 120 ms, and then the answer if it `answers`.
fn call_answered_in_parts(request: &Request, parts: usize, answers: bool) -> (Result<Value>, bool) {
    let (client, mut peer) = soyeht_platform::local::pair().unwrap();
    let link = crate::transport::link(client).unwrap();
    let rpc = Arc::new(Rpc::new(link.writer, link.close, 1));
    let (events, _inbox) = async_channel::unbounded();
    let router = router_of(Arc::clone(&rpc), events, Arc::default());
    let reader = std::thread::spawn(move || router.run(link.reader));
    let engine = std::thread::spawn(move || {
        let asked: Value = soyeht_protocol::frame::read_json(&mut peer)
            .unwrap()
            .unwrap();
        let result = serde_json::json!({"snapshotId": "s1", "cursor": "1", "parts": parts});
        let answer = serde_json::json!({"jsonrpc": "2.0", "id": asked["id"], "result": result});
        for message in (0..parts)
            .map(|index| snapshot_part(index, parts))
            .chain(answers.then_some(answer))
        {
            std::thread::sleep(Duration::from_millis(120));
            if write_json(&mut peer, &message).is_err() {
                return;
            }
        }
        // It stays there, silent, until the client leaves.
        assert!(!matches!(peer.read(&mut [0]), Ok(1)));
    });
    let result = rpc.call_within(request, Duration::from_millis(400));
    let lost = rpc.is_lost();
    rpc.close();
    engine.join().unwrap();
    reader.join().unwrap();
    (result, lost)
}

#[test]
fn a_snapshot_is_waited_for_while_its_parts_arrive_and_other_requests_keep_their_deadline() {
    let snapshot = Request::StateSnapshot(StateSnapshotParams {});
    let (whole, _) = call_answered_in_parts(&snapshot, 5, true);
    assert!(whole.is_ok(), "{whole:?}");
    let other = Request::AvatarList(AvatarListParams {});
    for (request, parts) in [(&snapshot, 1), (&other, 5)] {
        let (late, lost) = call_answered_in_parts(request, parts, false);
        assert!(matches!(late, Err(Error::Timeout(_))) && lost, "{late:?}");
    }
}

/// A window that hosts web panes and has none open.
struct NoPages;

impl crate::web_host::Pages for NoPages {
    fn page(&self, _: &str) -> Option<Arc<dyn crate::web_host::Page>> {
        None
    }
}

#[test]
fn a_web_command_right_after_welcome_is_served_only_once_accepted() {
    for accept in [true, false] {
        let (client, mut peer) = soyeht_platform::local::pair().unwrap();
        let peer_task = std::thread::spawn(move || {
            let greeting = serde_json::json!({
                "jsonrpc": "2.0",
                "method": "auth.challenge",
                "params": {"nonce": "AAAA", "engineId": "e1"},
            });
            write_json(&mut peer, &greeting).unwrap();
            let hello: Value = soyeht_protocol::frame::read_json(&mut peer)
                .unwrap()
                .unwrap();
            let welcome = serde_json::json!({
                "jsonrpc": "2.0",
                "id": hello["id"],
                "result": {
                    "engineVersion": "0",
                    "protocolVersion": 1,
                    "connectionId": "c1",
                    "role": "human_local",
                    "capabilities": [],
                    "dbId": "db",
                }
            });
            let command = serde_json::json!({
                "jsonrpc": "2.0",
                "id": 99,
                "method": method::WEB_COMMAND,
                "params": {
                    "paneId": "p1",
                    "command": "snapshot",
                    "args": {},
                    "timeoutMs": 1000,
                    "operationKey": "op-1",
                }
            });
            write_json(&mut peer, &welcome).unwrap();
            write_json(&mut peer, &command).unwrap();
            let sync: Value = soyeht_protocol::frame::read_json(&mut peer)
                .unwrap()
                .unwrap();
            let sync_reply = serde_json::json!({
                "jsonrpc": "2.0",
                "id": sync["id"],
                "result": {"avatars": [], "bindings": []},
            });
            write_json(&mut peer, &sync_reply).unwrap();
            soyeht_protocol::frame::read_json::<Value>(&mut peer).unwrap()
        });
        let (events, _inbox) = async_channel::unbounded();
        let link = crate::transport::link(client).unwrap();
        let host = Arc::new(Host::new(Arc::new(NoPages)));
        let session = Session::open(link, events, Some(host), Arc::default()).unwrap();
        let welcome = session
            .hello(handshake::hello("desktop", "0.1.0", None))
            .unwrap();
        // Ensure the reader has already processed the `web.command` queued behind `welcome`.
        session
            .rpc
            .call(&Request::AvatarList(AvatarListParams {}))
            .unwrap();
        if accept {
            session.accept(&welcome, "desktop");
        } else {
            session.rpc.close();
        }
        let reply = peer_task.join().unwrap();
        session.rpc.close();
        let _ = session.wait();
        let expected = accept.then_some(99);
        assert_eq!(reply.and_then(|msg| msg["id"].as_u64()), expected);
    }
}
