//! A write larger than the supervisor takes at once, or than a busy process does, goes out in
//! parts, one after the other, and a large file is not a failure of its language server.

use super::{
    pending::{core_with_a_ready_server_and_no_link, edit, read_frame, stored, waiting, written},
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
    /// The keys it was told to forget: an input under one of them would be taken twice.
    confirmed: std::collections::BTreeSet<String>,
    /// What was wrong with the inputs it was sent.
    faults: Vec<String>,
}

/// Links a supervisor whose process takes `takes[n]` bytes of its `n`th input, and everything
/// after those. Like the real one it answers a repeated input with its first receipt, and takes no
/// input over its bound.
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
                if received.confirmed.contains(&operation_key) {
                    received
                        .faults
                        .push(format!("{operation_key} is used again"));
                }
                let bytes = STANDARD.decode(bytes).unwrap();
                if bytes.len() > TERMINAL_PAYLOAD_BYTES {
                    received
                        .faults
                        .push(format!("{} bytes at once", bytes.len()));
                    return Response::Accepted { bytes: 0 };
                }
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
                received.confirmed.insert(operation_key);
                Response::Ok
            }
            Request::Drain { from_seq, .. } => quiet_read(from_seq),
            _ => Response::Ok,
        }
    });
    received
}

/// A ready server that was told of one open file, with a process that takes `takes`.
fn core_with_a_document(
    takes: &[usize],
) -> (Core, String, EditorFile, Arc<std::sync::Mutex<Received>>) {
    let (mut core, _directory, key) = core_with_a_ready_server_and_no_link();
    let received = link_taking(&mut core, takes);
    let file = open_rust_file(&mut core, "open");
    core.sync_language_document(&key, &file).unwrap();
    apply_until_idle(&mut core);
    (core, key, file, received)
}

/// A ready server, with no link, of a project the person trusts.
fn core_with_a_trusted_server() -> (Core, String) {
    let (mut core, directory, key) = core_with_a_ready_server_and_no_link();
    trust(&mut core, &directory);
    let server = language_mut(&mut core.languages, &key).unwrap();
    server.trust_recorded = true;
    (core, key)
}

/// Runs the tick five times, each after the longest wait for a process that takes nothing.
fn run_the_tick(core: &mut Core) {
    for _ in 0..5 {
        pass(core, 500);
        core.advance_language_servers();
        core.flush_later();
        apply_until_idle(core);
    }
}

/// Applies the jobs, and sends the confirmations that wait for a pass of the core: one batch of them
/// may be on its way when the next is queued.
fn apply_and_confirm(core: &mut Core) {
    apply_until_idle(core);
    for _ in 0..2 {
        core.flush_later();
        apply_until_idle(core);
    }
}

fn pass(core: &mut Core, ms: i64) {
    core.clock = Arc::new(crate::ports::testing::FixedClock(core.now_ms() + ms));
}

/// What is left with the supervisor once every write is over: no receipt, and no fault.
fn assert_settled(received: &Received) {
    assert_eq!(received.faults, [""; 0]);
    let left: Vec<_> = received.receipts.keys().collect();
    assert!(left.is_empty(), "receipts were left behind: {left:?}");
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
    assert_settled(&received);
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
    let (mut core, key, mut file, received) = core_with_a_document(&[]);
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
    // What the engine before was told each time the process took nothing is told to this one too.
    for ticks in [0, 1, 2] {
        an_engine_starts_again_after(ticks);
    }
}

fn an_engine_starts_again_after(ticks: usize) {
    let (mut core, _directory, key) = core_with_a_ready_server_and_no_link();
    // One part, nothing four times, nine bytes, and nothing many times.
    let mut takes = vec![0; 20];
    (takes[0], takes[5]) = (usize::MAX, 9);
    let received = link_taking(&mut core, &takes);
    let mut file = open_rust_file(&mut core, "open");
    let large = "x".repeat(TERMINAL_PAYLOAD_BYTES * 3);
    edit(&mut core, &key, &mut file, &large);
    apply_until_idle(&mut core);
    for _ in 0..ticks {
        run_the_tick(&mut core);
    }
    let some = if ticks == 0 { 0 } else { 9 };
    let taken = received.lock().unwrap().bytes.len();
    assert_eq!(taken, TERMINAL_PAYLOAD_BYTES + some);

    core.languages = stored(&core);
    assert!(!language(&core.languages, &key).unwrap().lost_writes());
    run_until(&mut core, 2 * takes.len());

    let received = received.lock().unwrap();
    assert_eq!(texts(&received.bytes), [large]);
    assert_settled(&received);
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
        assert_settled(&received);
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

/// Runs the tick often enough for `inputs` inputs.
fn run_until(core: &mut Core, inputs: usize) {
    for _ in 0..=inputs / 5 {
        run_the_tick(core);
    }
}

#[test]
fn a_process_counts_as_failed_only_when_it_takes_nothing_64_times_in_a_row() {
    // What it takes in between starts the count again.
    for takes in [vec![0; 63], [vec![0; 63], vec![9], vec![0; 63]].concat()] {
        let (mut core, key, _, received) = core_with_a_document(&takes);
        run_until(&mut core, takes.len());
        assert_eq!(state(&core, &key), (LspState::Ready, 1, 0));
        let received = received.lock().unwrap();
        assert_eq!(texts(&received.bytes), ["fn main() {}\n"]);
        assert_settled(&received);
    }
    let (mut core, key, _, received) = core_with_a_document(&[0; 64]);
    run_until(&mut core, 64);
    assert_eq!(state(&core, &key).0, LspState::Unavailable);
    assert_eq!(received.lock().unwrap().sizes.len(), 64);
}

#[test]
fn a_process_that_takes_nothing_is_tried_again_after_a_wait_that_grows() {
    let (mut core, _directory, key) = core_with_a_ready_server_and_no_link();
    let received = link_taking(&mut core, &[0; 60]);
    core.watch.pretend_active();
    core.clock = Arc::new(crate::ports::testing::FixedClock(core.now_ms()));
    let file = open_rust_file(&mut core, "open");
    core.sync_language_document(&key, &file).unwrap();
    apply_until_idle(&mut core);

    let tries = |core: &mut Core| {
        for _ in 0..3 {
            core.advance_language_servers();
            apply_until_idle(core);
        }
        received.lock().unwrap().sizes.len()
    };
    for (number, wait) in [20, 40, 80, 160, 320, 500, 500].into_iter().enumerate() {
        let mut next = crate::tick_due::Next::default();
        crate::languages::watching::due(&core, &mut next);
        let due = std::time::Duration::from_millis(wait);
        assert_eq!(next.soonest(), Some(due), "the tick runs in time");
        pass(&mut core, wait as i64 - 1);
        assert_eq!(tries(&mut core), number + 1, "early: {wait}");
        pass(&mut core, 1);
        assert_eq!(tries(&mut core), number + 2, "due: {wait}");
    }
    // A clock that is set back does not stretch the wait.
    pass(&mut core, -3_600_000);
    assert_eq!(tries(&mut core), 9);
}

#[test]
fn typing_in_two_documents_leaves_one_change_of_each_waiting() {
    let (mut core, _directory, key) = core_with_a_ready_server_and_no_link();
    let received = link_taking(&mut core, &[]);
    let mut files = ["first", "second"].map(|name| open_rust_file(&mut core, name));
    for file in &files {
        core.sync_language_document(&key, file).unwrap();
    }
    apply_until_idle(&mut core);
    received.lock().unwrap().bytes.clear();
    for number in 0..20 {
        for file in &mut files {
            edit(&mut core, &key, file, &format!("text {number}"));
        }
    }
    // The one on its way, and the last one of each.
    let expected = [
        written("didChange", "first.rs", "text 0"),
        written("didChange", "first.rs", "text 19"),
        written("didChange", "second.rs", "text 19"),
    ];
    assert_eq!(waiting(&core, &key), expected);

    apply_and_confirm(&mut core);
    let received = received.lock().unwrap();
    assert_eq!(texts(&received.bytes), ["text 0", "text 19", "text 19"]);
    assert_settled(&received);
}

#[test]
fn a_change_that_a_request_was_made_after_is_not_replaced() {
    let (mut core, key, mut file, _) = core_with_a_document(&[0; 9]);
    edit(&mut core, &key, &mut file, "asked about");
    let request = json!({"jsonrpc":"2.0","id":7,"method":"textDocument/documentSymbol",
        "params":{"textDocument":{"uri":"file:///workspace/open.rs"}}});
    core.send_language_value(&key, &request).unwrap();
    edit(&mut core, &key, &mut file, "replaced");
    edit(&mut core, &key, &mut file, "last");

    let expected = [
        written("didOpen", "open.rs", "fn main() {}\n"),
        written("didChange", "open.rs", "asked about"),
        written("documentSymbol", "open.rs", ""),
        written("didChange", "open.rs", "last"),
    ];
    assert_eq!(waiting(&core, &key), expected);
}

#[test]
fn a_server_dropped_in_the_middle_of_a_write_leaves_no_receipt() {
    for engine_starts_again in [false, true] {
        // Two parts and a part of the third go out, and then nothing.
        let whole = usize::MAX;
        let takes = [whole, whole, whole, 9, 0, 0, 0, 0, 0, 0];
        let (mut core, key, mut file, received) = core_with_a_document(&takes);
        let large = "x".repeat(TERMINAL_PAYLOAD_BYTES * 4);
        edit(&mut core, &key, &mut file, &large);
        apply_until_idle(&mut core);
        let held: Vec<_> = received.lock().unwrap().receipts.keys().cloned().collect();
        assert_eq!(held.len(), 4, "{held:?}");

        if engine_starts_again {
            core.languages = stored(&core);
            for operation_key in &held {
                assert!(core.languages.keeps_receipt(operation_key));
            }
            assert!(!core.languages.keeps_receipt("of-nobody"));
        }
        crate::languages::parking::park(&mut core, &key, None).unwrap();
        apply_and_confirm(&mut core);

        assert_eq!(state(&core, &key).2, 0);
        assert_settled(&received.lock().unwrap());
    }
}

#[test]
fn a_document_that_outgrows_the_limit_is_closed_and_opened_again_when_it_is_smaller() {
    let (mut core, key, mut file, received) = core_with_a_document(&[]);
    let server = language_mut(&mut core.languages, &key).unwrap();
    server.diagnostics.insert("open".into(), Vec::new());
    server.lost_diagnostics.insert("open".into(), (1, 0));
    for edits in 0..2 {
        file.revision += edits;
        file.draft_text = Some("x".repeat(soyeht_lsp::DOCUMENT_BYTES + 1).into());
        core.editor.insert(file.clone());
        let refused = core.sync_language_document(&key, &file);
        assert!(matches!(refused, Err(errors::Error::FileTooLarge(_))));
    }
    // Closed once: it is not open the second time.
    assert_eq!(waiting(&core, &key), [written("didClose", "open.rs", "")]);
    let server = language(&core.languages, &key).unwrap();
    assert!(server.diagnostics.is_empty() && server.lost_diagnostics.is_empty());
    edit(&mut core, &key, &mut file, "small");
    apply_and_confirm(&mut core);

    let received = received.lock().unwrap();
    assert_eq!(texts(&received.bytes), ["fn main() {}\n", "", "small"]);
    assert_settled(&received);
}

#[test]
fn a_server_that_stopped_reading_has_its_own_kind_in_the_log() {
    let kind = |error| soyeht_platform::log::Failure::failure_kind(&errors::lsp(error));
    assert_eq!(kind(soyeht_lsp::Error::Stalled), "lsp_stalled");
}
