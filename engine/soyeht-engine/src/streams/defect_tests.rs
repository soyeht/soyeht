use super::*;
use crate::{outbox, test_panes::insert_terminal_pane};
use serde_json::json;
use soyeht_protocol::{event, frame::Frame, limits, method};

fn connect_with_marks(core: &mut Core) -> (String, outbox::Receiver) {
    let (tx, rx) = outbox::channel_of(core.marks().clone());
    let id = core.connect(true, true, tx).unwrap();
    let hello = json!({"jsonrpc":"2.0","id":0,"method":method::HELLO,"params":{"client":"test","clientVersion":"1","protocolVersion":1}});
    core.dispatch(&id, hello).unwrap();
    (id, rx)
}

async fn drain_ready(rx: &mut outbox::Receiver) -> Vec<Frame> {
    let mut frames = Vec::new();
    while let std::task::Poll::Ready(packet) = futures_util::poll!(std::pin::pin!(rx.next())) {
        frames.push(packet.unwrap().unwrap().frame);
    }
    frames
}

fn screen<'a>(core: &'a mut Core, pane: &str) -> &'a mut crate::screen::Screen {
    &mut core.panes.get_mut(pane).unwrap().screen
}

/// Follows `pane` as an app that has seen its history up to `next`.
fn follow(core: &mut Core, conn: &str, pane: &str, next: u64) {
    let params = json!({"paneId": pane, "from": "tail"});
    core.stream_request(conn, json!(1), method::PANE_STREAM_SUBSCRIBE, &params)
        .unwrap();
    let streams = &mut core.clients.get_mut(conn).unwrap().streams;
    let sub = streams.get_mut(pane).unwrap();
    (sub.replaying, sub.next) = (false, next);
}

fn remove_the_files_of(session: &std::path::Path) {
    for entry in std::fs::read_dir(session).unwrap() {
        std::fs::remove_file(entry.unwrap().path()).unwrap();
    }
}

fn printed(frames: &[Frame], text: &[u8]) -> bool {
    frames
        .iter()
        .any(|frame| matches!(frame, Frame::Terminal { bytes, .. } if bytes == text))
}

fn gaps(frames: &[Frame]) -> Vec<Value> {
    let json = frames.iter().filter_map(|frame| match frame {
        Frame::Json(raw) => Some(serde_json::from_slice::<Value>(raw).unwrap()),
        _ => None,
    });
    json.filter(|message| message["method"] == event::STREAM_GAP)
        .collect()
}

#[tokio::test]
async fn subscribe_reply_precedes_stream_frames_while_commit_waits_for_flush() {
    let root = crate::test_paths::scratch_folder("sub-order");
    let mut core = Core::open(&root).unwrap();
    let pane = insert_terminal_pane(&mut core, &root, "shell", false);
    let screen = &mut core.panes.get_mut(&pane).unwrap().screen;
    screen.append_data_flushed(0, b"hello".to_vec()).unwrap();
    let (conn, mut rx) = connect_with_marks(&mut core);
    drain_ready(&mut rx).await;
    core.marks().lag();
    core.marks().commit_undurable();
    let params = json!({"paneId": pane, "from": "tail"});
    core.stream_request(&conn, json!(1), method::PANE_STREAM_SUBSCRIBE, &params)
        .unwrap();
    core.pump_streams().unwrap();
    assert!(drain_ready(&mut rx).await.is_empty());
    core.marks().flush();
    let frames = drain_ready(&mut rx).await;
    assert!(frames.len() >= 3, "{frames:?}");
    let Frame::Json(first) = &frames[0] else {
        panic!("expected subscribe reply first");
    };
    let Frame::Json(second) = &frames[1] else {
        panic!("expected replay_start second");
    };
    assert_eq!(serde_json::from_slice::<Value>(first).unwrap()["id"], 1);
    let second: Value = serde_json::from_slice(second).unwrap();
    assert_eq!(second["method"], event::STREAM_REPLAY_START);
    assert!(frames.iter().any(|f| matches!(f, Frame::Terminal { .. })));
}

#[tokio::test]
async fn unreadable_segment_stops_only_its_subscription_and_other_panes_continue() {
    let root = crate::test_paths::scratch_folder("seg-err");
    let mut core = Core::open(&root).unwrap();
    let bad = insert_terminal_pane(&mut core, &root, "bad", false);
    let good = insert_terminal_pane(&mut core, &root, "good", false);
    screen(&mut core, &bad).recording = true;
    for chunk in 0..(limits::TAIL_BYTES / limits::TERMINAL_PAYLOAD_BYTES) + 2 {
        let offset = (chunk * limits::TERMINAL_PAYLOAD_BYTES) as u64;
        let data = vec![b'a'; limits::TERMINAL_PAYLOAD_BYTES];
        screen(&mut core, &bad)
            .append_data_flushed(offset, data)
            .unwrap();
    }
    let (first, mut first_rx) = connect_with_marks(&mut core);
    let (second, mut second_rx) = connect_with_marks(&mut core);
    for (conn, pane) in [(&first, &bad), (&first, &good), (&second, &good)] {
        follow(&mut core, conn, pane, 0);
    }
    remove_the_files_of(&root.join("sessions").join(&bad));
    screen(&mut core, &good)
        .append_data_flushed(0, b"live-ok".to_vec())
        .unwrap();
    core.pump_streams().unwrap();
    assert!(!core.clients[&first].outbox.is_closed() && !core.clients[&second].outbox.is_closed());
    let frames = drain_ready(&mut first_rx).await;
    assert_eq!(gaps(&frames).len(), 1);
    assert!(printed(&frames, b"live-ok"));
    assert!(printed(&drain_ready(&mut second_rx).await, b"live-ok"));

    let end = screen(&mut core, &bad).next_offset();
    screen(&mut core, &bad)
        .append_data_deferred(end, b"after-gap".to_vec())
        .unwrap();
    let mut after = Vec::new();
    while core.clients[&first].streams[&bad].next < core.panes[&bad].screen.next_offset() {
        core.pump_streams().unwrap();
        after.extend(drain_ready(&mut first_rx).await);
    }
    assert!(printed(&after, b"after-gap"));
}

#[tokio::test]
async fn unreadable_segment_with_nothing_after_sends_gap_and_delivers_next_output() {
    let root = crate::test_paths::scratch_folder("seg-err-empty");
    let mut core = Core::open(&root).unwrap();
    let bad = insert_terminal_pane(&mut core, &root, "bad", false);
    let session = root.join("sessions").join(&bad);
    screen(&mut core, &bad).recording = true;
    screen(&mut core, &bad)
        .append_data_flushed(0, b"on-disk".to_vec())
        .unwrap();
    let end = screen(&mut core, &bad).next_offset();
    *screen(&mut core, &bad) = crate::screen::Screen::open(&session, true).unwrap();
    let (conn, mut rx) = connect_with_marks(&mut core);
    follow(&mut core, &conn, &bad, 0);
    remove_the_files_of(&session);
    core.pump_streams().unwrap();
    assert!(!core.clients[&conn].outbox.is_closed());
    let gaps = gaps(&drain_ready(&mut rx).await);
    assert_eq!(gaps.len(), 1);
    assert_eq!(gaps[0]["params"]["fromOffset"], "0");
    assert_eq!(gaps[0]["params"]["toOffset"], end.to_string());
    screen(&mut core, &bad)
        .append_data_deferred(end, b"next-out".to_vec())
        .unwrap();
    core.pump_streams().unwrap();
    assert!(printed(&drain_ready(&mut rx).await, b"next-out"));
}

#[test]
fn a_damaged_record_takes_neither_the_text_before_it_nor_the_segments_after_it() {
    let root = crate::test_paths::scratch_folder("damaged-record");
    let mut core = Core::open(&root).unwrap();
    let pane = insert_terminal_pane(&mut core, &root, "shell", false);
    let session = root.join("sessions").join(&pane);
    let screen = screen(&mut core, &pane);
    screen.recording = true;
    screen.append_data_flushed(0, b"healthy".to_vec()).unwrap();
    let file = std::fs::read_dir(&session).unwrap().next().unwrap();
    let file = file.unwrap().path();
    let healthy = std::fs::metadata(&file).unwrap().len();
    screen.append_data_flushed(7, b"damaged".to_vec()).unwrap();
    let screen = crate::screen::Screen::open(&session, true).unwrap();
    let end = screen.next_offset();
    let cut = std::fs::OpenOptions::new().write(true).open(&file).unwrap();
    cut.set_len(healthy).unwrap();

    screen.read(0, end, 100).unwrap_err();
    let (at, records) = screen.read_after_damage(0, end, 100);
    assert_eq!((at, records.last().unwrap().end()), (0, 7));
    let (at, records) = screen.read_after_damage(7, end, 100);
    assert!(at == end && records.is_empty());
}
