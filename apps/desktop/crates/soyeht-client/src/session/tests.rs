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
    let router = Router {
        accepted: Arc::new(AtomicBool::new(true)),
        rpc,
        assembly: Arc::new(Mutex::new(SnapshotAssembler::default())),
        cursor: Arc::new(AtomicU64::new(0)),
        events,
        streams: TerminalStreams::default(),
        attachments: ResponseAttachments::default(),
        host: None,
    };
    assert!(matches!(router.run(Cursor::new(wire)), Error::Disconnected));
    (
        download.join().unwrap(),
        other.map(|call| call.join().unwrap()),
    )
}

#[test]
fn a_download_is_answered_with_the_attachment_that_came_before_its_result() {
    let (download, _) = serve(attachment_answer(1, &[1, 2, 3], true), false);
    let (result, bytes) = download.unwrap();
    assert_eq!(bytes, [1, 2, 3]);
    assert_eq!(result["data"]["name"], "base.png");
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
