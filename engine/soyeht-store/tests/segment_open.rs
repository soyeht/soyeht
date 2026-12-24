//! Opening a segment log flushes its newest file, where a record that was written and never
//! flushed can be, and owes the flush of the older ones. The test names the files flushed: how
//! long a flush takes is the machine's. It sets the process-wide disk failure, so this file holds
//! a single test.
#![cfg(feature = "test-support")]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use soyeht_store::{
    segments::{Log, Record, SharedRecord, slow_disk},
    test_support::{append_unsynced, take_flushed},
};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};
use uuid::Uuid;

/// The segment files of the log, oldest first.
fn segment_files(directory: &Path) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = fs::read_dir(directory)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    files.sort();
    files
}

fn record(n: u64) -> SharedRecord {
    Record::Data {
        offset: n * 65536,
        bytes: vec![67; 65536],
    }
    .into()
}

#[test]
fn start_flushes_the_newest_file_and_owes_the_others_and_a_failed_flush_wedges_nothing() {
    let directory = std::env::temp_dir().join(format!("soyeht-segment-open-{}", Uuid::new_v4()));
    let mut log = Log::open(&directory).unwrap();
    // 32 records of 64 KiB fill several segments.
    for n in 0..32 {
        log.append(record(n)).unwrap();
    }
    // The engine ends after writing a record and before its flush.
    append_unsynced(&mut log, record(32)).unwrap();
    drop(log);
    let mut older = segment_files(&directory);
    let newest = older.pop().unwrap();
    assert!(older.len() >= 3);
    take_flushed();

    // Start flushes one file before it returns: the newest, so the record is on the disk before
    // anything can acknowledge it (an agent pane has no other flush before its acknowledgement).
    let mut log = Log::open(&directory).unwrap();
    assert_eq!(take_flushed(), [newest], "start flushed");
    assert_eq!(log.next_offset(), 33 * 65536);
    // The older files are owed, to the flush that precedes an acknowledgement.
    let owed = log.take_unsynced().unwrap();
    owed.flush().unwrap();
    assert_eq!(take_flushed(), older, "each older file, and not the newest");

    // A flush that fails is owed again and leaves the log able to take the next record.
    append_unsynced(&mut log, record(33)).unwrap();
    let owed = log.take_unsynced().unwrap();
    slow_disk::fail(true);
    assert!(owed.flush().is_err());
    log.restore_unsynced(&owed);
    assert!(
        log.append(record(34)).is_err(),
        "a failing disk fails the append"
    );
    slow_disk::fail(false);
    log.append(record(34)).unwrap();
    assert_eq!(log.next_offset(), 35 * 65536);
    assert!(
        log.take_unsynced().is_none(),
        "the append flushed the file it wrote"
    );

    // A torn last record is cut off, and that file is flushed once before the open returns.
    drop(log);
    let last = segment_files(&directory).pop().unwrap();
    fs::OpenOptions::new()
        .append(true)
        .open(&last)
        .unwrap()
        .write_all(&[0, 1, 2])
        .unwrap();
    take_flushed();
    let log = Log::open(&directory).unwrap();
    assert!(log.recovered_truncated_tail);
    assert_eq!(take_flushed(), [last], "the truncated file, once");

    fs::remove_dir_all(directory).unwrap();
}
