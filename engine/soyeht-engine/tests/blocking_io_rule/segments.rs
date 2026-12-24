//! The rule for the segment files of a pane: a terminal's history is written off the Core lock
//! (ADR 0095).

use super::{allowed_calls, calls_by_file, calls_to, shipped_engine_sources};

/// Where a pane's segment files are written on the caller's thread, which waits for the disk as long
/// as the disk takes. `Append::write`, which the terminals go through, is not here: it refuses a
/// thread that holds the Core lock (ADR 0095). The table may not grow: output is queued with
/// `Screen::append_deferred` and `terminal_writes` writes it off the lock.
const SEGMENT_WRITES: &[(&str, usize, &str)] = &[
    (
        "soyeht-engine/src/agents/recovery.rs",
        2,
        "still under the lock: what an adapter said, and the gap before it",
    ),
    (
        "soyeht-engine/src/agents/switching/commit.rs",
        1,
        "still under the lock: what the new adapter said while the switch ran",
    ),
    (
        "soyeht-engine/src/screen.rs",
        1,
        "the flushed append in records, which the switch uses",
    ),
    (
        "soyeht-engine/src/screen/recorder.rs",
        2,
        "the flushed append itself",
    ),
];

fn segment_writes(shipped: &str) -> usize {
    [".append_flushed", ".append_data_flushed", "log.append"]
        .iter()
        .map(|name| calls_to(shipped, name))
        .sum()
}

/// The files of the terminal path, which hold the Core lock or run for who holds it.
const TERMINAL_PATH: &[&str] = &[
    "soyeht-engine/src/screen.rs",
    "soyeht-engine/src/screen/recorder.rs",
    "soyeht-engine/src/streams.rs",
    "soyeht-engine/src/terminal_drain.rs",
    "soyeht-engine/src/terminal_writes.rs",
];

/// What opens, writes, flushes or removes a file.
const FILE_WORK: &[&str] = &[
    "fs::",
    "File::",
    "OpenOptions",
    "write_all(",
    "set_len(",
    "sync_all(",
    "sync_data(",
];

fn file_work(shipped: &str) -> usize {
    shipped
        .lines()
        .filter(|line| !line.trim_start().starts_with("//"))
        .filter(|line| FILE_WORK.iter().any(|work| line.contains(work)))
        .count()
}

#[test]
fn terminal_history_is_not_written_under_the_core_lock() {
    assert_eq!(
        calls_by_file(segment_writes),
        allowed_calls(SEGMENT_WRITES),
        "a segment file is written on a thread that may hold the Core lock (ADR 0095): queue the \
         output with Screen::append_deferred and let terminal_writes write it"
    );
    let sources = shipped_engine_sources();
    for path in TERMINAL_PATH {
        let source = sources.iter().find(|(file, _)| file == path);
        let (_, shipped) = source.expect("a file of the terminal path moved");
        assert_eq!(
            file_work(shipped),
            0,
            "{path} works on a file, and the terminal path holds the Core lock (ADR 0095)"
        );
    }
}

#[test]
fn the_segment_rule_recognises_a_write() {
    assert_eq!(segment_writes("screen.append_flushed(record)?;"), 1);
    assert_eq!(segment_writes("self.log.append(record)?;"), 1);
    assert_eq!(segment_writes("screen.append_deferred(record)?;"), 0);
    assert_eq!(file_work("let mut file = OpenOptions::new();"), 1);
    assert_eq!(file_work("// fs::write"), 0);
}
