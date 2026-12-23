//! A record reaches a segment file in three steps: `prepare` and `commit` touch only memory, and
//! `write` does the work on files with no access to the log (ADR 0095).
#![cfg(feature = "test-support")]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod support;

use soyeht_platform::hold_cost;
use soyeht_store::{
    database::Error,
    segments::{Log, Record, SharedRecord},
    test_support::append_unsynced,
};
use std::{fs, io::Write};
use support::Profile;

const CHUNK: usize = 65536;

/// The record `n` of a log of whole chunks, each of one byte repeated.
fn chunk(n: u64) -> SharedRecord {
    Record::Data {
        offset: n * CHUNK as u64,
        bytes: vec![n as u8; CHUNK],
    }
    .into()
}

/// Checks that the log holds the chunks up to `count`, whole and in order.
fn assert_holds(log: &Log, count: u64) {
    assert_eq!(log.next_offset(), count * CHUNK as u64);
    let read: Vec<SharedRecord> = log
        .read(0, log.next_offset(), usize::MAX)
        .unwrap()
        .into_iter()
        .map(Into::into)
        .collect();
    assert_eq!(read, (0..count).map(chunk).collect::<Vec<_>>());
}

#[test]
fn unsynced_records_are_readable_and_owe_one_flush_per_segment_until_it_is_taken() {
    let directory = Profile::new();
    let mut log = Log::open(&directory.0).unwrap();
    assert!(log.take_unsynced().is_none());
    // Enough output to fill the first segment and move on to the next.
    for n in 0..10 {
        append_unsynced(
            &mut log,
            Record::Data {
                offset: n * 65536,
                bytes: vec![66; 65536],
            }
            .into(),
        )
        .unwrap();
    }
    assert_eq!(log.next_offset(), 10 * 65536);
    assert_eq!(
        log.read(0, 3, 3).unwrap(),
        vec![Record::Data {
            offset: 0,
            bytes: vec![66; 3]
        }]
    );

    let owed = log.take_unsynced().unwrap();
    owed.flush().unwrap();
    assert!(log.take_unsynced().is_none(), "the flush is owed once");

    // A flush that failed is owed again, and a later synchronous append covers its segment.
    append_unsynced(
        &mut log,
        Record::Gap {
            from: 10 * 65536,
            to: 10 * 65536 + 1,
        },
    )
    .unwrap();
    let failed = log.take_unsynced().unwrap();
    log.restore_unsynced(&failed);
    assert!(log.take_unsynced().is_some());
    append_unsynced(
        &mut log,
        Record::Gap {
            from: 10 * 65536 + 1,
            to: 10 * 65536 + 2,
        },
    )
    .unwrap();
    log.append(Record::Gap {
        from: 10 * 65536 + 2,
        to: 10 * 65536 + 3,
    })
    .unwrap();
    assert!(log.take_unsynced().is_none());

    drop(log);
    let log = Log::open(&directory.0).unwrap();
    assert_eq!(log.next_offset(), 10 * 65536 + 3);
}

#[test]
fn records_are_the_logs_only_once_their_write_is_taken_in() {
    let directory = Profile::new();
    let mut log = Log::open(&directory.0).unwrap();
    let append = log.prepare(vec![chunk(0), chunk(1)]).unwrap();
    assert_eq!(fs::read_dir(&directory.0).unwrap().count(), 0);
    append.write().unwrap();
    assert_eq!(log.next_offset(), 0, "nobody was told of the write yet");
    log.commit(&append).unwrap();
    assert_holds(&log, 2);

    // Of two writes prepared from one place only the first is taken in.
    let first = log.prepare(vec![chunk(2)]).unwrap();
    let late = log.prepare(vec![chunk(2)]).unwrap();
    first.write().unwrap();
    log.commit(&first).unwrap();
    assert!(matches!(
        log.commit(&late),
        Err(Error::InvalidTerminalRecord)
    ));
    assert_holds(&log, 3);
}

#[test]
fn a_thread_that_holds_a_lock_may_not_write() {
    let directory = Profile::new();
    let mut log = Log::open(&directory.0).unwrap();
    let append = log.prepare(vec![chunk(0)]).unwrap();
    hold_cost::start();
    let refused = append.write();
    hold_cost::finish();
    assert!(matches!(refused, Err(Error::SegmentWriteUnderLock)));
    assert_eq!(fs::read_dir(&directory.0).unwrap().count(), 0);
    append.write().unwrap();
}

/// A write that crossed into a new segment and was never taken in (it failed on the way) leaves
/// bytes in both files. The next one, with what arrived meanwhile, writes over them.
#[test]
fn a_write_that_failed_across_a_rotation_is_made_again_with_no_gap_and_no_repeat() {
    let directory = Profile::new();
    let mut log = Log::open(&directory.0).unwrap();
    for n in 0..6 {
        append_unsynced(&mut log, chunk(n)).unwrap();
    }
    log.prepare(vec![chunk(6), chunk(7)])
        .unwrap()
        .write()
        .unwrap();
    let mut files: Vec<_> = fs::read_dir(&directory.0)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    files.sort();
    assert_eq!(files.len(), 2, "the write crossed into a new segment");
    for file in &files {
        let mut file = fs::OpenOptions::new().append(true).open(file).unwrap();
        file.write_all(b"half a record").unwrap();
    }

    let again = log.prepare((6..12).map(chunk).collect()).unwrap();
    again.write().unwrap();
    log.commit(&again).unwrap();
    assert_holds(&log, 12);
    drop(log);
    let log = Log::open(&directory.0).unwrap();
    assert!(!log.recovered_truncated_tail);
    assert_holds(&log, 12);
}
