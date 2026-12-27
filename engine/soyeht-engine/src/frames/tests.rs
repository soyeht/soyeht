//! Remote WebSocket Ping/Pong liveness and single pre-hello handshake deadline.

use super::*;
use crate::{core::Core, test_paths};
use futures_util::{SinkExt, StreamExt};
use std::sync::Mutex;
use tokio::net::TcpListener;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream, connect_async, tungstenite::Message};

const FAST: Keepalive = Keepalive {
    idle: Duration::from_secs(30),
    pong: Duration::from_secs(20),
};

async fn ws_pair() -> (
    transport::Reader,
    transport::Writer,
    WebSocketStream<MaybeTlsStream<tokio::net::TcpStream>>,
) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        transport::websocket(stream).await.unwrap()
    });
    let (client, _) = connect_async(format!("ws://{addr}")).await.unwrap();
    let (reader, writer) = server.await.unwrap();
    (reader, writer, client)
}

#[tokio::test(start_paused = true)]
async fn silent_remote_websocket_is_pinged_and_closed_when_nothing_answers() {
    let (_reader, writer, _silent_peer) = ws_pair().await;
    let (_outbox, receiver) = outbox::channel();
    let liveness = Liveness::new(FAST);
    liveness.reads(true);
    let started = Instant::now();

    let reason = write_frames(receiver, writer, Some(liveness)).await;
    assert_eq!(reason, CloseReason::KeepaliveTimeout);
    assert_eq!(started.elapsed(), FAST.idle + FAST.pong);
}

/// A terminal that writes all the time says nothing about whether somebody still reads it.
#[tokio::test(start_paused = true)]
async fn a_connection_we_only_write_to_is_asked_and_ended_as_well() {
    let (_reader, writer, _silent_peer) = ws_pair().await;
    let (outbox, receiver) = outbox::channel();
    let liveness = Liveness::new(FAST);
    liveness.reads(true);
    let task = tokio::spawn(write_frames(receiver, writer, Some(liveness)));
    for _ in 0..(FAST.idle + 2 * FAST.pong).as_secs() {
        outbox.send(Frame::Json(b"{}".to_vec()));
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
    assert!(task.is_finished(), "nobody asked the silent peer");
    assert_eq!(task.await.unwrap(), CloseReason::KeepaliveTimeout);
}

/// While a request is answered in turn nobody reads the pong, and that is not the peer's fault.
#[tokio::test(start_paused = true)]
async fn a_connection_whose_request_is_being_answered_is_not_ended() {
    let (_reader, writer, _peer) = ws_pair().await;
    let (_outbox, receiver) = outbox::channel();
    let liveness = Liveness::new(FAST);
    liveness.reads(false);
    let mut task = tokio::spawn(write_frames(receiver, writer, Some(Arc::clone(&liveness))));
    let long = 4 * (FAST.idle + FAST.pong);
    assert!(tokio::time::timeout(long, &mut task).await.is_err());
    liveness.reads(true);
    assert_eq!(task.await.unwrap(), CloseReason::KeepaliveTimeout);
}

/// The buffers fill up, and one frame stands in its write with nobody to take it. What is sent
/// meanwhile is too little to close the connection as a slow consumer.
#[tokio::test(start_paused = true)]
async fn a_frame_nobody_takes_ends_the_connection() {
    let (_reader, writer, _silent_peer) = ws_pair().await;
    let (outbox, receiver) = outbox::channel();
    let liveness = Liveness::new(FAST);
    liveness.reads(false);
    let task = tokio::spawn(write_frames(receiver, writer, Some(liveness)));
    for _ in 0..100 {
        if task.is_finished() {
            break;
        }
        outbox.send(Frame::Json(vec![b' '; limits::JSON_BYTES / 2]));
        tokio::time::sleep((FAST.idle + FAST.pong) / 8).await;
    }
    assert!(task.is_finished(), "the write stood still for ever");
    assert_eq!(task.await.unwrap(), CloseReason::KeepaliveTimeout);
}

#[tokio::test(start_paused = true)]
async fn a_peer_that_only_answers_the_ping_stays_connected() {
    let (_reader, writer, mut peer) = ws_pair().await;
    let (outbox, receiver) = outbox::channel();
    let liveness = Liveness::new(FAST);
    liveness.reads(true);
    let task = tokio::spawn(write_frames(receiver, writer, Some(Arc::clone(&liveness))));
    for _ in 0..5 {
        assert!(matches!(peer.next().await, Some(Ok(Message::Ping(_)))));
        liveness.note_inbound();
    }
    assert!(!task.is_finished());
    outbox.close(CloseReason::PeerClosed);
    assert_eq!(task.await.unwrap(), CloseReason::PeerClosed);
}

/// The other half of the question: the reader counts the answer, which is no frame of ours.
#[tokio::test]
async fn an_answered_ping_counts_as_a_sign_of_life() {
    let (mut reader, mut writer, mut peer) = ws_pair().await;
    writer.ping().await.unwrap();
    assert!(matches!(peer.next().await, Some(Ok(Message::Ping(_)))));
    peer.flush().await.unwrap();
    assert!(matches!(
        reader.next_incoming().await,
        Ok(Some(Incoming::Alive))
    ));
}

#[tokio::test(start_paused = true)]
async fn local_connections_never_ping_or_time_out_when_silent() {
    let (engine, _app) = soyeht_platform::local::asynchronous::pair().unwrap();
    let (_reader, writer) = transport::local(engine);
    let (outbox, receiver) = outbox::channel();
    let task = tokio::spawn(write_frames(receiver, writer, None));

    tokio::time::advance(REMOTE_KEEPALIVE.idle + 2 * REMOTE_KEEPALIVE.pong).await;
    assert!(!task.is_finished());
    outbox.close(CloseReason::PeerClosed);
    assert_eq!(task.await.unwrap(), CloseReason::PeerClosed);
}

#[tokio::test(start_paused = true)]
async fn pre_hello_deadline_is_counted_once_from_start_and_pairing_extends_it() {
    let folder = test_paths::scratch_folder("frames-deadline");
    let core = Arc::new(Mutex::new(Core::open(&folder).unwrap()));
    let (mut reader, _writer, mut peer) = ws_pair().await;
    let id = {
        let mut guard = core.lock().unwrap();
        let (outbox, _rx) = outbox::channel();
        guard.connect(false, false, outbox).unwrap()
    };

    // A WebSocket Ping sent before hello must not extend the 5 s handshake deadline.
    let started = Instant::now();
    let mut reading = Reading::new(None);
    let read = tokio::spawn({
        let core = Arc::clone(&core);
        let id = id.clone();
        async move { reading.next_frame(&core, &id, &mut reader).await }
    });
    tokio::time::advance(Duration::from_secs(3)).await;
    peer.send(Message::Ping(Default::default())).await.unwrap();
    let reason = read.await.unwrap().unwrap_err();
    assert_eq!(reason, CloseReason::HandshakeTimeout);
    assert_eq!(started.elapsed(), HANDSHAKE_TIMEOUT);

    // Once pairing has begun, the deadline is PAIRING_WINDOW_SECONDS (10 min).
    core.lock()
        .unwrap()
        .clients
        .get_mut(&id)
        .unwrap()
        .pair_request = Some("req-1".into());
    let wait = handshake_wait(&core, id).await.unwrap();
    assert_eq!(
        wait,
        Some(Duration::from_secs(limits::PAIRING_WINDOW_SECONDS as u64))
    );
}
