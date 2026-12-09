use super::*;
use soyeht_protocol::{AvatarPackageReadParams, attachment::attachment_frames, frame::write_json};
use std::io::{Cursor, Write};

/// A writer that says, when the request has been written, that it is waiting for its answer.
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

/// What an engine sends for a package read: the frames of the bytes, and then the answer.
fn engine_bytes(id: u64, bytes: &[u8], name: &str, frames: bool) -> Vec<u8> {
    let reference = AttachmentRef {
        attachment_id: uuid::Uuid::new_v4().to_string(),
        mime_type: "image/png".into(),
        name: name.into(),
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
    let answer = serde_json::json!({"jsonrpc": "2.0", "id": id, "result": {"data": reference}});
    write_json(&mut wire, &answer).unwrap();
    wire
}

fn serve(wire: Vec<u8>) -> Result<(Value, Vec<u8>)> {
    let (signal, written) = mpsc::channel();
    let rpc = Arc::new(Rpc::new(Box::new(Written(signal)), Arc::new(|| {}), 1));
    let caller = {
        let rpc = Arc::clone(&rpc);
        std::thread::spawn(move || rpc.call_download(&read_request()))
    };
    written.recv().unwrap();
    let (events, _inbox) = async_channel::unbounded();
    let router = Router {
        accepted: Arc::new(AtomicBool::new(true)),
        rpc,
        assembly: Arc::new(Mutex::new(SnapshotAssembler::default())),
        cursor: Arc::new(AtomicU64::new(0)),
        events,
        streams: TerminalStreams::default(),
        attachments: AttachmentAssembler::new(limits::ATTACHMENT_PAYLOAD_BYTES).unwrap(),
        host: None,
    };
    assert!(matches!(router.run(Cursor::new(wire)), Error::Disconnected));
    caller.join().unwrap()
}

#[test]
fn a_download_is_answered_with_the_attachment_that_came_before_its_result() {
    let (result, bytes) = serve(engine_bytes(1, &[1, 2, 3], "base.png", true)).unwrap();
    assert_eq!(bytes, [1, 2, 3]);
    assert_eq!(result["data"]["name"], "base.png");
}

#[test]
fn an_answer_whose_attachment_never_came_fails_the_call_and_not_the_connection() {
    assert!(serve(engine_bytes(1, &[1, 2, 3], "base.png", false)).is_err());
}
