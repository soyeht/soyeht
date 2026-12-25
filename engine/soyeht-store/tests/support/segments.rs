//! Logs of whole chunks, for the tests of the segment files.

use super::Profile;
use soyeht_store::{
    segments::{Log, Record, SharedRecord},
    test_support::append_unsynced,
};

pub const CHUNK: usize = 65536;

/// The record `n` of a log of whole chunks, each of one byte repeated.
pub fn chunk(n: u64) -> SharedRecord {
    Record::Data {
        offset: n * CHUNK as u64,
        bytes: vec![n as u8; CHUNK],
    }
    .into()
}

/// A log that holds the chunks up to `count`.
pub fn log_of(count: u64) -> (Profile, Log) {
    let directory = Profile::new();
    let mut log = Log::open(&directory.0).unwrap();
    for n in 0..count {
        append_unsynced(&mut log, chunk(n)).unwrap();
    }
    (directory, log)
}

/// Checks that the log holds the chunks up to `count`, whole and in order.
pub fn assert_holds(log: &Log, count: u64) {
    assert_eq!(log.next_offset(), count * CHUNK as u64);
    let read: Vec<SharedRecord> = log
        .read(0, log.next_offset(), usize::MAX)
        .unwrap()
        .into_iter()
        .map(Into::into)
        .collect();
    assert_eq!(read, (0..count).map(chunk).collect::<Vec<_>>());
}
