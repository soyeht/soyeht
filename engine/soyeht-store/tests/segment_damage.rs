//! A damaged file of a pane's history costs what cannot be read in it and nothing else, and is
//! kept aside (contract 07, section 5).
#![cfg(feature = "test-support")]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod support;

use soyeht_protocol::limits;
use soyeht_store::{
    Error,
    segments::{
        KEPT_SET_ASIDE, Log, Record, SharedRecord, Size, busy_disk, full_disk, remove_set_aside,
    },
    test_support::append_unsynced,
};
use std::{
    fs,
    path::{Path, PathBuf},
};
use support::{
    Profile,
    segments::{CHUNK, assert_holds, chunk, log_of},
};

/// The chunks of one segment file.
const IN_A_FILE: u64 = 7;
/// The size of a chunk in a file, with its header and checksum.
const RECORD: usize = 13 + CHUNK + 4;

fn segment(directory: &Profile, number: u64) -> PathBuf {
    directory.0.join(format!("{number:016x}.pty"))
}

/// The clean copy of a file, until it takes its place.
fn copy_of(path: &Path) -> PathBuf {
    path.with_extension("pty.clean")
}

/// Where the record `n` of a file starts.
fn at(n: usize) -> usize {
    8 + n * RECORD
}

fn change(path: &Path, with: impl FnOnce(&mut Vec<u8>)) {
    let mut bytes = fs::read(path).unwrap();
    with(&mut bytes);
    fs::write(path, bytes).unwrap();
}

/// The files set aside, the oldest first.
fn set_aside(directory: &Profile) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = fs::read_dir(&directory.0)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.to_string_lossy().contains(".pty.damaged-"))
        .collect();
    found.sort_by_key(|path| path.extension().unwrap().to_owned());
    found
}

fn kind(log: &Log) -> &str {
    &log.damage.as_ref().unwrap().kind
}

/// Checks that the next open finds nothing wrong and the chunks up to `count`.
fn assert_opens_whole(directory: &Profile, count: u64) {
    let log = Log::open(&directory.0).unwrap();
    assert!(log.damage.is_none() && log.is_writable());
    assert_holds(&log, count);
}

/// Checks that the log has the chunks up to `count` but for `lost`, which are one gap.
fn assert_lost(log: &Log, lost: std::ops::Range<u64>, count: u64) {
    let offset = |n: u64| n * CHUNK as u64;
    assert_eq!(log.next_offset(), offset(count));
    let read = log
        .read(log.first_offset(), log.next_offset(), usize::MAX)
        .unwrap();
    let read: Vec<SharedRecord> = read.into_iter().map(Into::into).collect();
    let mut expected: Vec<_> = (0..lost.start).map(chunk).collect();
    expected.push(Record::Gap {
        from: offset(lost.start),
        to: offset(lost.end),
    });
    expected.extend((lost.end..count).map(chunk));
    assert!(read == expected, "the log holds something else");
}

/// Damages the file `number` of a log of three files with `damage`, and checks that the next opens
/// find all but `lost`, keep the file as it was, and write on in clean ones.
fn older_file_damaged(number: u64, lost: std::ops::Range<u64>, damage: impl FnOnce(&mut Vec<u8>)) {
    let (directory, log) = log_of(20);
    drop(log);
    let path = segment(&directory, number);
    change(&path, damage);
    let damaged = fs::read(&path).unwrap();

    let log = Log::open(&directory.0).unwrap();
    assert_eq!(log.damage.as_ref().unwrap().files, 1);
    assert_lost(&log, lost.clone(), 20);
    drop(log);
    let mut log = Log::open(&directory.0).unwrap();
    assert!(log.damage.is_none(), "it was put right by the first open");
    append_unsynced(&mut log, chunk(20)).unwrap();
    assert_lost(&log, lost, 21);
    let kept = set_aside(&directory);
    assert_eq!(kept.len(), 1);
    assert!(fs::read(&kept[0]).unwrap() == damaged, "it was changed");
}

#[test]
fn damage_in_the_middle_of_a_record_restores_the_records_before_it() {
    let (directory, log) = log_of(3);
    drop(log);
    let path = segment(&directory, 0);
    change(&path, |bytes| bytes[at(1) + 1000] ^= 1);
    let damaged = fs::read(&path).unwrap();

    let mut log = Log::open(&directory.0).unwrap();
    assert_eq!(kind(&log), "SegmentChecksumMismatch");
    assert!(log.is_writable() && !log.recovered_truncated_tail);
    assert_holds(&log, 1);
    for n in 1..4 {
        append_unsynced(&mut log, chunk(n)).unwrap();
    }
    assert_holds(&log, 4);
    assert!(fs::read(&set_aside(&directory)[0]).unwrap() == damaged);
}

#[test]
fn an_older_file_damaged_in_the_middle_of_a_record_costs_the_rest_of_that_file() {
    older_file_damaged(1, IN_A_FILE + 2..2 * IN_A_FILE, |bytes| {
        bytes[at(2) + 1000] ^= 1;
    });
}

#[test]
fn an_older_file_cut_in_a_record_keeps_the_newer_ones_after_a_declared_gap() {
    older_file_damaged(0, 3..IN_A_FILE, |bytes| bytes.truncate(at(3) + 100));
}

#[test]
fn an_older_file_cut_at_the_end_of_a_record_is_a_declared_gap() {
    older_file_damaged(0, 3..IN_A_FILE, |bytes| bytes.truncate(at(3)));
}

#[test]
fn a_file_with_a_damaged_header_costs_that_file() {
    older_file_damaged(1, IN_A_FILE..2 * IN_A_FILE, |bytes| bytes[0] ^= 1);
}

#[test]
fn an_older_file_of_zero_length_costs_that_file() {
    older_file_damaged(1, IN_A_FILE..2 * IN_A_FILE, Vec::clear);
}

/// The oldest file has nothing before it to be a gap after.
#[test]
fn an_oldest_file_that_cannot_be_read_leaves_the_log_to_begin_after_it() {
    let (directory, log) = log_of(20);
    drop(log);
    change(&segment(&directory, 0), |bytes| bytes[0] ^= 1);
    let log = Log::open(&directory.0).unwrap();
    assert_eq!(kind(&log), "InvalidSegmentHeader");
    assert_eq!(log.first_offset(), IN_A_FILE * CHUNK as u64);
    assert_eq!(log.next_offset(), 20 * CHUNK as u64);
    assert_eq!(set_aside(&directory).len(), 1);
}

/// The newest file has nothing after it: what it held is lost, and its number is used again. A file
/// with nothing in it is what an engine that was killed leaves, and is not kept.
#[test]
fn a_newest_file_that_cannot_be_read_is_followed_by_a_clean_one() {
    let damages: [fn(&mut Vec<u8>); 2] = [Vec::clear, |bytes| bytes[0] ^= 1];
    for (kept, damage) in damages.into_iter().enumerate() {
        let (directory, log) = log_of(20);
        drop(log);
        change(&segment(&directory, 2), damage);
        let mut log = Log::open(&directory.0).unwrap();
        assert_holds(&log, 2 * IN_A_FILE);
        assert_eq!(set_aside(&directory).len(), kept);
        for n in 2 * IN_A_FILE..17 {
            append_unsynced(&mut log, chunk(n)).unwrap();
        }
        drop(log);
        let log = Log::open(&directory.0).unwrap();
        assert!(log.damage.is_none());
        assert_holds(&log, 17);
    }
}

#[test]
fn a_file_that_tells_again_what_the_ones_before_it_told_is_not_used() {
    let (directory, log) = log_of(20);
    drop(log);
    fs::copy(segment(&directory, 0), segment(&directory, 1)).unwrap();
    let log = Log::open(&directory.0).unwrap();
    assert_eq!(kind(&log), "InvalidTerminalRecord");
    assert_lost(&log, IN_A_FILE..2 * IN_A_FILE, 20);
}

#[test]
fn something_else_in_the_place_of_a_file_is_moved_aside() {
    let (directory, log) = log_of(20);
    drop(log);
    let path = segment(&directory, 1);
    fs::remove_file(&path).unwrap();
    fs::create_dir(&path).unwrap();
    fs::write(path.join("note"), "kept").unwrap();
    let log = Log::open(&directory.0).unwrap();
    assert_eq!(kind(&log), "InvalidSegmentEntry");
    assert_lost(&log, IN_A_FILE..2 * IN_A_FILE, 20);
    let kept = set_aside(&directory);
    assert_eq!(fs::read(kept[0].join("note")).unwrap(), b"kept");
}

#[test]
fn a_file_in_the_place_of_the_folder_is_kept_in_the_new_folder() {
    let profile = Profile::new();
    let folder = profile.0.join("pane");
    fs::write(&folder, "a file").unwrap();
    let mut log = Log::open(&folder).unwrap();
    assert_eq!(kind(&log), "AlreadyExists");
    assert!(log.keeps_set_aside());
    append_unsynced(&mut log, chunk(0)).unwrap();
    assert_holds(&log, 1);
    let kept = fs::read(folder.join("history.damaged-1")).unwrap();
    assert_eq!(kept, b"a file");
}

#[cfg(unix)]
#[test]
fn a_file_the_engine_may_not_open_costs_that_file_and_one_it_may_only_read_costs_nothing() {
    use std::os::unix::fs::PermissionsExt as _;
    let allow = |path: &Path, mode| {
        fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
    };
    if soyeht_platform::user::id().unwrap() == "0" {
        eprintln!("skipped: no mode keeps this user from a file");
        return;
    }
    let (directory, log) = log_of(20);
    drop(log);
    allow(&segment(&directory, 1), 0o000);
    let log = Log::open(&directory.0).unwrap();
    assert_eq!(kind(&log), "PermissionDenied");
    assert_lost(&log, IN_A_FILE..2 * IN_A_FILE, 20);

    let (directory, log) = log_of(20);
    drop(log);
    allow(&segment(&directory, 2), 0o400);
    let mut log = Log::open(&directory.0).unwrap();
    assert_eq!(kind(&log), "PermissionDenied");
    append_unsynced(&mut log, chunk(20)).unwrap();
    assert_holds(&log, 21);

    // The folder is the engine's own: it takes it back.
    drop(log);
    allow(&directory.0, 0o000);
    assert_holds(&Log::open(&directory.0).unwrap(), 21);
}

#[test]
fn a_pane_keeps_the_last_few_files_set_aside_until_they_are_removed() {
    let (directory, log) = log_of(1);
    drop(log);
    let path = segment(&directory, 0);
    let damages = KEPT_SET_ASIDE as u8 + 3;
    for n in 0..damages {
        let mut log = Log::open(&directory.0).unwrap();
        append_unsynced(&mut log, chunk(1)).unwrap();
        drop(log);
        // Which one it is can be read in the bytes.
        change(&path, |bytes| bytes[at(1) + 100] = 100 + n);
    }
    let log = Log::open(&directory.0).unwrap();
    let kept: Vec<u8> = set_aside(&directory)
        .iter()
        .map(|path| fs::read(path).unwrap()[at(1) + 100])
        .collect();
    let newest = 100 + damages - KEPT_SET_ASIDE as u8..100 + damages;
    assert_eq!(kept, newest.collect::<Vec<_>>());

    assert!(log.keeps_set_aside());
    remove_set_aside(&directory.0).unwrap();
    assert!(set_aside(&directory).is_empty());
    let log = Log::open(&directory.0).unwrap();
    assert!(!log.keeps_set_aside());
    assert_holds(&log, 1);
}

/// With no room for the clean copy the damaged file is not changed and nothing is written: the log is
/// read as it is, and the next open puts it right.
#[test]
fn damage_that_cannot_be_set_aside_is_not_written_to() {
    let (directory, log) = log_of(20);
    drop(log);
    let path = segment(&directory, 1);
    change(&path, |bytes| bytes.truncate(at(2) + 100));
    let damaged = fs::read(&path).unwrap();
    let full = || {
        full_disk::leave(Some(100));
        let log = Log::open(&directory.0).unwrap();
        full_disk::leave(None);
        log
    };
    let mut log = full();
    let damage = log.damage.as_ref().unwrap();
    assert_eq!(damage.refusal.as_deref(), Some("StorageFull"));
    assert_eq!(damage.kind, "UnexpectedEof");
    assert!(!log.is_writable());
    assert_lost(&log, IN_A_FILE + 2..2 * IN_A_FILE, 20);
    // While the disk is still full, a write fails without touching the damaged file.
    full_disk::leave(Some(100));
    let refused = log.prepare(vec![chunk(20)]).unwrap().write();
    full_disk::leave(None);
    assert!(matches!(refused, Err(Error::SegmentsNotWritable)));
    assert!(!log.is_writable());
    assert!(fs::read(&path).unwrap() == damaged);
    assert!(set_aside(&directory).is_empty());

    // Once there is room, the next write settles the log, sets the damaged file aside, and goes on.
    let append = log.prepare(vec![chunk(20)]).unwrap();
    append.write().unwrap();
    log.commit(&append).unwrap();
    assert!(log.is_writable() && !copy_of(&path).exists());
    assert_lost(&log, IN_A_FILE + 2..2 * IN_A_FILE, 21);
    assert_eq!(set_aside(&directory).len(), 1);
    remove_set_aside(&directory.0).unwrap();
    assert!(set_aside(&directory).is_empty());
}

/// Where a file takes no second name, an engine that ends between the two moves leaves the place
/// empty.
#[test]
fn a_clean_copy_whose_place_is_empty_takes_it() {
    let (directory, log) = log_of(20);
    drop(log);
    let path = segment(&directory, 1);
    fs::rename(&path, copy_of(&path)).unwrap();
    assert_opens_whole(&directory, 20);
    assert!(path.exists() && !copy_of(&path).exists());
}

#[test]
fn a_file_the_disk_does_not_read_for_now_is_left_for_the_next_start() {
    let (directory, log) = log_of(20);
    drop(log);
    busy_disk::refuse(Some(1));
    let log = Log::open(&directory.0).unwrap();
    busy_disk::refuse(None);
    let damage = log.damage.as_ref().unwrap();
    assert_eq!(damage.refusal.as_deref(), Some("ResourceBusy"));
    assert!(!log.is_writable());
    assert_lost(&log, IN_A_FILE..2 * IN_A_FILE, 20);
    assert!(set_aside(&directory).is_empty());

    assert_opens_whole(&directory, 20);
}

#[test]
fn a_full_disk_reopen_retry_trims_a_straddling_record() {
    let (directory, log) = log_of(20);
    drop(log);
    change(&segment(&directory, 1), |bytes| {
        bytes.truncate(at(2) + 100);
    });
    full_disk::leave(Some(100));
    let mut log = Log::open(&directory.0).unwrap();
    full_disk::leave(None);
    assert!(!log.is_writable());

    let base = 20 * CHUNK as u64;
    let part = |at: u64, byte: u8| -> SharedRecord {
        Record::Data {
            offset: at,
            bytes: vec![byte; 100],
        }
        .into()
    };
    // First try settles the damaged file and writes the first record, then runs out of room.
    full_disk::leave(Some(at(2) + 200));
    let first = log
        .prepare(vec![part(base, 1), part(base + 100, 2)])
        .unwrap();
    assert!(first.write().is_err());
    full_disk::leave(None);

    // Next try presents both records as one straddling record.
    let mut both = vec![1u8; 100];
    both.extend(vec![2u8; 100]);
    let second = log
        .prepare(vec![
            Record::Data {
                offset: base,
                bytes: both.clone(),
            }
            .into(),
        ])
        .unwrap();
    second.write().unwrap();
    log.commit(&second).unwrap();
    assert!(log.is_writable());
    assert_eq!(log.next_offset(), base + 200);
    let read = log.read(base, base + 200, usize::MAX).unwrap();
    assert_eq!(read.len(), 2);
    let got: Vec<u8> = read
        .into_iter()
        .filter_map(|record| match record {
            Record::Data { bytes, .. } => Some(bytes),
            Record::Gap { .. } => None,
        })
        .flatten()
        .collect();
    assert_eq!(got, both);
}

/// The sizes of the output that is not read for now are there when it is.
#[test]
fn a_busy_disk_costs_no_size_the_output_was_written_at() {
    let (directory, mut log) = log_of(IN_A_FILE + 2);
    let noted = |chunks: u64, cols| Size {
        from: chunks * CHUNK as u64,
        cols,
        rows: 24,
    };
    let written = noted(IN_A_FILE + 1, 119);
    assert!(log.note_size(written));
    append_unsynced(&mut log, chunk(IN_A_FILE + 2)).unwrap();
    drop(log);

    busy_disk::refuse(Some(1));
    let mut log = Log::open(&directory.0).unwrap();
    busy_disk::refuse(None);
    assert_eq!(log.sizes_since(0), []);
    assert!(log.note_size(noted(1, 56)));
    assert!(!log.owes_size(), "it would be owed until the next start");
    drop(log);

    assert_eq!(Log::open(&directory.0).unwrap().sizes_since(0), [written]);
}

/// The first file is as large as one gets, so there is room for one gap past its records.
#[test]
fn a_full_file_that_loses_the_next_one_again_ends_in_one_longer_gap() {
    let directory = Profile::new();
    let mut log = Log::open(&directory.0).unwrap();
    let rest = limits::SEGMENT_BYTES - at(IN_A_FILE as usize) - (RECORD - CHUNK);
    let sizes = [CHUNK; IN_A_FILE as usize].into_iter().chain([rest]);
    for size in sizes.chain([CHUNK; 3 * IN_A_FILE as usize]) {
        let (offset, bytes) = (log.next_offset(), vec![7; size].into());
        append_unsynced(&mut log, Record::Data { offset, bytes }).unwrap();
    }
    let end = log.next_offset();
    drop(log);
    let full = fs::metadata(segment(&directory, 0)).unwrap().len();
    assert_eq!(full, limits::SEGMENT_BYTES as u64);
    for lost in 1..3 {
        fs::remove_file(segment(&directory, lost)).unwrap();
        assert_eq!(kind(&Log::open(&directory.0).unwrap()), "SegmentHole");
        let log = Log::open(&directory.0).unwrap();
        assert!(log.damage.is_none(), "it was put right by the first open");
        let from = (IN_A_FILE as usize * CHUNK + rest) as u64;
        let to = from + lost * IN_A_FILE * CHUNK as u64;
        let gaps = log.read(from, end, usize::MAX).unwrap();
        assert_eq!(gaps[0], Record::Gap { from, to });
        assert_eq!((gaps[1].from(), log.next_offset()), (to, end));
    }
}
