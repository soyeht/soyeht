//! A segment log written without flushing never waits for the disk, not even when it creates a
//! segment or removes the oldest one; the flush it owes does, once, when it is taken. The test
//! names what was flushed: how long the writing takes is the machine's.
#![cfg(feature = "test-support")]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use soyeht_store::{
    segments::{Log, Record},
    test_support::{append_unsynced, take_flushed},
};
use std::fs;
use uuid::Uuid;

#[test]
fn rotation_and_retention_owe_their_flush_instead_of_waiting_for_it() {
    let directory = std::env::temp_dir().join(format!("soyeht-slow-segments-{}", Uuid::new_v4()));
    let mut log = Log::open(&directory).unwrap();
    take_flushed();

    // 520 records of 64 KiB cross about 65 segments and past the retention limit, so the log
    // creates segments and removes old ones all along, and flushes neither them nor its
    // directory.
    for n in 0..520 {
        append_unsynced(
            &mut log,
            Record::Data {
                offset: n * 65536,
                bytes: vec![67; 65536],
            }
            .into(),
        )
        .unwrap();
    }
    assert!(log.first_offset() > 0, "retention removed old segments");
    assert!(take_flushed().is_empty(), "writing flushed");

    let owed = log.take_unsynced().unwrap();
    owed.flush().unwrap();
    // The files owed are every segment in the folder, and the directory is made durable last.
    let mut owed: Vec<_> = std::fs::read_dir(&directory)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|extension| extension == "pty"))
        .collect();
    owed.sort();
    assert!(owed.len() > 1, "more than one file was owed: {owed:?}");
    owed.push(directory.clone());
    assert_eq!(take_flushed(), owed);
    assert!(log.take_unsynced().is_none());

    // A flush that failed is owed again, directory included.
    let tail = 520 * 65536;
    let record = Record::Data {
        offset: tail,
        bytes: b"tail".to_vec(),
    };
    append_unsynced(&mut log, record.into()).unwrap();
    let failed = log.take_unsynced().unwrap();
    log.restore_unsynced(&failed);
    assert!(log.take_unsynced().is_some());

    fs::remove_dir_all(directory).unwrap();
}
