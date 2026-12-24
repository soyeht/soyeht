//! A write larger than the supervisor takes at once, or than a busy process does, goes out in
//! parts, one after the other, and a large file is not a failure of its language server.

use super::{
    pending::{core_with_a_ready_server_and_no_link, edit, read_frame, stored},
    *,
};
use soyeht_protocol::{LspState, limits::TERMINAL_PAYLOAD_BYTES};

/// What a supervisor was sent, and the receipts it still holds: `(accepted, fingerprint)`.
#[derive(Default)]
struct Received {
    bytes: Vec<u8>,
    /// The size of each input it was sent, whatever the process took of it.
    sizes: Vec<usize>,
    receipts: std::collections::BTreeMap<String, (usize, String)>,
}

/// Links a supervisor whose process takes `takes[n]` bytes of its `n`th input, and everything
/// after those. Like the real one it answers a repeated input with its first receipt.
fn link_taking(core: &mut Core, takes: &[usize]) -> Arc<std::sync::Mutex<Received>> {
    core.background = crate::offload::Background::default();
    let received = Arc::new(std::sync::Mutex::new(Received::default()));
    let (record, takes) = (Arc::clone(&received), takes.to_vec());
    link_answering(core, move |request, _| {
        let mut received = record.lock().unwrap();
        match request {
            Request::Input {
                bytes,
                operation_key,
                fingerprint,
                ..
            } => {
                if let Some((accepted, known)) = received.receipts.get(&operation_key) {
                    assert_eq!(*known, fingerprint, "an input identity was reused");
                    return Response::Accepted { bytes: *accepted };
                }
                let bytes = STANDARD.decode(bytes).unwrap();
                let taken = takes
                    .get(received.sizes.len())
                    .copied()
                    .unwrap_or(usize::MAX);
                let taken = taken.min(bytes.len());
                received.sizes.push(bytes.len());
                received.bytes.extend(&bytes[..taken]);
                let receipt = (taken, fingerprint);
                received.receipts.insert(operation_key, receipt);
                Response::Accepted { bytes: taken }
            }
            Request::ConfirmInput { operation_key } => {
                received.receipts.remove(&operation_key);
                Response::Ok
            }
            Request::Drain { from_seq, .. } => quiet_read(from_seq),
            _ => Response::Ok,
        }
    });
    received
}

/// A ready server, with no link, of a project the person trusts.
fn core_with_a_trusted_server() -> (Core, String) {
    let (mut core, directory, key) = core_with_a_ready_server_and_no_link();
    trust(&mut core, &directory);
    let server = language_mut(&mut core.languages, &key).unwrap();
    server.trust_recorded = true;
    (core, key)
}

fn run_the_tick(core: &mut Core) {
    for _ in 0..5 {
        core.advance_language_servers();
        core.flush_later();
        apply_until_idle(core);
    }
}

fn state(core: &Core, key: &str) -> (LspState, u32, usize) {
    let server = language(&core.languages, key).unwrap();
    (
        server.state.clone(),
        server.generation,
        server.pending_writes.len(),
    )
}

/// The texts of the frames in `bytes`, in order.
fn texts(mut bytes: &[u8]) -> Vec<String> {
    let mut texts = Vec::new();
    while !bytes.is_empty() {
        let head = std::str::from_utf8(&bytes[..bytes.len().min(64)]).unwrap();
        let (header, _) = head.split_once("\r\n\r\n").unwrap();
        let body: usize = header["Content-Length: ".len()..].parse().unwrap();
        let (frame, rest) = bytes.split_at(header.len() + 4 + body);
        texts.push(read_frame(frame).2);
        bytes = rest;
    }
    texts
}

#[test]
fn a_large_document_goes_in_parts_in_order_whatever_the_process_takes_at_once() {
    let (mut core, _directory, key) = core_with_a_ready_server_and_no_link();
    // The process takes a part of the second input, and nothing of the third.
    let received = link_taking(&mut core, &[usize::MAX, 1_000, 0]);
    let mut file = open_rust_file(&mut core, "open");
    let large = "a line of code\n".repeat(20_000);

    edit(&mut core, &key, &mut file, &large);
    edit(&mut core, &key, &mut file, "short");
    apply_until_idle(&mut core);
    run_the_tick(&mut core);

    let received = received.lock().unwrap();
    assert_eq!(texts(&received.bytes), [large, "short".into()]);
    assert_eq!(received.sizes.iter().max(), Some(&TERMINAL_PAYLOAD_BYTES));
    assert!(received.receipts.is_empty(), "a receipt was left behind");
    assert_eq!(state(&core, &key), (LspState::Ready, 1, 0));
}

#[test]
fn a_write_is_split_only_past_what_the_supervisor_takes_at_once() {
    let whole = TERMINAL_PAYLOAD_BYTES;
    for (size, parts) in [
        (whole, vec![whole]),
        (whole + 1, vec![whole, 1]),
        (whole * 4 + 3, vec![whole, whole, whole, whole, 3]),
    ] {
        let (mut core, directory, key) = core_with_a_ready_server_and_no_link();
        let received = link_taking(&mut core, &[]);
        let mut file = open_rust_file(&mut core, "open");
        let uri = file_uri(&directory, &file.relative_path).unwrap();
        // A text that makes the first message of the file exactly `size` bytes.
        let frame = |length: usize| {
            let message = soyeht_lsp::did_open(&uri, "rust", 2, &"x".repeat(length));
            soyeht_lsp::encode(&message).unwrap().len()
        };
        let length = size - (frame(size) - size);
        assert_eq!(frame(length), size);

        edit(&mut core, &key, &mut file, &"x".repeat(length));
        apply_until_idle(&mut core);

        assert_eq!(received.lock().unwrap().sizes, parts, "{size} bytes");
        assert_eq!(state(&core, &key), (LspState::Ready, 1, 0));
    }
}

#[test]
fn typing_in_a_large_document_does_not_pile_up_writes() {
    let (mut core, _directory, key) = core_with_a_ready_server_and_no_link();
    let received = link_taking(&mut core, &[]);
    let mut file = open_rust_file(&mut core, "open");
    core.sync_language_document(&key, &file).unwrap();
    apply_until_idle(&mut core);
    let large = "x".repeat(200_000);
    for number in 0..20 {
        edit(&mut core, &key, &mut file, &format!("{number} {large}"));
    }
    // The one on its way, and the last one.
    assert_eq!(state(&core, &key).2, 2);

    apply_until_idle(&mut core);
    let sent = texts(&received.lock().unwrap().bytes);
    assert_eq!(sent.len(), 3);
    assert!(sent[1].starts_with("0 ") && sent[2].starts_with("19 "));
}

#[test]
fn an_engine_that_starts_again_in_the_middle_of_a_write_finishes_it_once() {
    let (mut core, _directory, key) = core_with_a_ready_server_and_no_link();
    let received = link_taking(&mut core, &[usize::MAX, 0]);
    let mut file = open_rust_file(&mut core, "open");
    let large = "x".repeat(TERMINAL_PAYLOAD_BYTES * 3);
    edit(&mut core, &key, &mut file, &large);
    apply_until_idle(&mut core);
    assert_eq!(received.lock().unwrap().bytes.len(), TERMINAL_PAYLOAD_BYTES);

    core.languages = stored(&core);
    assert!(!language(&core.languages, &key).unwrap().lost_writes());
    run_the_tick(&mut core);

    let received = received.lock().unwrap();
    assert_eq!(texts(&received.bytes), [large]);
    assert!(received.receipts.is_empty(), "a receipt was left behind");
}

#[test]
fn an_edit_before_the_write_of_the_engine_before_goes_on_does_not_replace_it() {
    for linked in [true, false] {
        let (mut core, _directory, key) = core_with_a_ready_server_and_no_link();
        // The first part goes out and the process takes nothing of the second.
        let received = link_taking(&mut core, &[usize::MAX, usize::MAX, 0]);
        let mut file = open_rust_file(&mut core, "open");
        core.sync_language_document(&key, &file).unwrap();
        apply_until_idle(&mut core);
        let opened = received.lock().unwrap().bytes.len();
        let large = "x".repeat(TERMINAL_PAYLOAD_BYTES * 3);
        edit(&mut core, &key, &mut file, &large);
        apply_until_idle(&mut core);
        let sent = received.lock().unwrap().bytes.len() - opened;
        assert_eq!(sent, TERMINAL_PAYLOAD_BYTES);

        core.languages = stored(&core);
        let link = core.ptyd.take_if(|_| !linked);
        edit(&mut core, &key, &mut file, "after the start");
        core.ptyd = link.or(core.ptyd.take());
        run_the_tick(&mut core);

        let received = received.lock().unwrap();
        let sent = texts(&received.bytes);
        assert_eq!(sent[1..], [large, "after the start".into()], "{linked}");
        assert!(received.receipts.is_empty(), "a receipt was left behind");
    }
}

#[test]
fn a_write_too_large_to_store_starts_the_server_again_if_the_engine_ends_before_it_is_over() {
    let (mut core, key) = core_with_a_trusted_server();
    link_taking(&mut core, &[usize::MAX, 0]);
    let mut file = open_rust_file(&mut core, "open");
    core.sync_language_document(&key, &file).unwrap();
    apply_until_idle(&mut core);
    edit(&mut core, &key, &mut file, &"x".repeat(900_000));
    apply_until_idle(&mut core);
    assert_eq!(state(&core, &key), (LspState::Ready, 1, 1));

    core.languages = stored(&core);
    // A small text, typed before the link is back, does not hide what was lost.
    core.lose_supervisor_link();
    edit(&mut core, &key, &mut file, "short");
    assert!(language(&core.languages, &key).unwrap().lost_writes());
    let held = language_process(&core, &key, "language-process");
    let closed = link_recording_closes(&mut core);
    core.reconcile_language_servers(&[held]).unwrap();

    let server = language(&core.languages, &key).unwrap();
    assert_eq!((server.generation, server.documents.len()), (2, 1));
    assert!(server.pending_writes.is_empty());
    apply_until_idle(&mut core);
    assert_eq!(*closed.lock().unwrap(), ["language-process"]);
}

#[test]
fn a_file_past_the_limit_is_refused_and_its_server_goes_on() {
    let (mut core, key) = core_with_a_trusted_server();
    link_taking(&mut core, &[]);
    let mut file = open_rust_file(&mut core, "open");
    file.disk_text = "x".repeat(soyeht_lsp::DOCUMENT_BYTES + 1).into();
    core.editor.insert(file.clone());

    core.track_language_file(&file);
    let refused = core.require_language_server(&file);
    assert!(
        matches!(refused, Err(errors::Error::FileTooLarge(_))),
        "{refused:?}"
    );
    assert_eq!(state(&core, &key), (LspState::Ready, 1, 0));

    // Every byte of the longest text escaped is still a message the server is sent.
    file.disk_text = "\u{1}".repeat(soyeht_lsp::DOCUMENT_BYTES).into();
    core.editor.insert(file.clone());
    core.require_language_server(&file).unwrap();
    apply_until_idle(&mut core);
    assert_eq!(state(&core, &key), (LspState::Ready, 1, 0));
}

#[test]
fn a_process_that_reads_nothing_for_long_counts_as_failed() {
    let (mut core, _directory, key) = core_with_a_ready_server_and_no_link();
    link_taking(&mut core, &[0; 100]);
    let file = open_rust_file(&mut core, "open");
    core.sync_language_document(&key, &file).unwrap();
    apply_until_idle(&mut core);
    let start = core.now_ms();
    core.clock = Arc::new(crate::ports::testing::FixedClock(start));
    run_the_tick(&mut core);
    assert_eq!(state(&core, &key), (LspState::Ready, 1, 1));

    core.clock = Arc::new(crate::ports::testing::FixedClock(start + 30_000));
    run_the_tick(&mut core);
    assert_eq!(state(&core, &key).0, LspState::Unavailable);
}
