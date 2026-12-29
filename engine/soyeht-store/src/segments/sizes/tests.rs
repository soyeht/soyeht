use super::*;
use crate::segments::{Log, Record, SharedRecord};
use std::fs;
use uuid::Uuid;

const NEWEST: usize = limits::TERMINAL_SIZES;

fn size(from: u64, cols: u16) -> Size {
    let rows = 24;
    Size { from, cols, rows }
}

/// A folder of one pane's output, gone with the test.
struct Pane(PathBuf);

impl Pane {
    /// A log with something noted at each of these records.
    fn noted_at(&self, records: [u64; 3], note: impl Fn(&mut Log, usize, u64) -> bool) -> Log {
        let mut log = self.open();
        for (index, record) in records.into_iter().enumerate() {
            let from = record * limits::TERMINAL_PAYLOAD_BYTES as u64;
            while log.next_offset() < from {
                write(&mut log, limits::TERMINAL_PAYLOAD_BYTES);
            }
            assert!(note(&mut log, index, from));
        }
        log
    }

    fn new() -> Self {
        let directory = std::env::temp_dir().join(format!("soyeht-next-sizes-{}", Uuid::new_v4()));
        fs::create_dir_all(&directory).unwrap();
        Self(directory)
    }

    fn open(&self) -> Log {
        Log::open(&self.0).unwrap()
    }

    /// A log with ten bytes, written at 80 columns.
    fn begun(&self) -> Log {
        let mut log = self.open();
        log.note_size(size(0, 80));
        write(&mut log, 10);
        log
    }

    fn file(&self) -> PathBuf {
        self.0.join(FILE)
    }

    fn lines(&self) -> Vec<String> {
        let text = fs::read_to_string(self.file()).unwrap_or_default();
        text.lines().map(str::to_owned).collect()
    }

    /// A log whose output is of three sizes, and the sizes it says.
    fn written(&self) -> Vec<Size> {
        let mut log = self.open();
        for (at, cols) in [(0, 80), (10, 119), (20, 56)] {
            assert!(log.note_size(size(at, cols)));
            write(&mut log, 10);
        }
        log.sizes_since(0)
    }
}

impl Drop for Pane {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

fn write(log: &mut Log, count: usize) {
    let offset = log.next_offset();
    let bytes = vec![b'x'; count];
    append(log, vec![Record::Data { offset, bytes }.into()]);
}

/// The three steps of a write, with nothing between them.
fn append(log: &mut Log, records: Vec<SharedRecord>) {
    let append = log.prepare(records).unwrap();
    append.write().unwrap();
    log.commit(&append).unwrap();
}

#[test]
fn a_replay_is_told_the_size_in_force_at_its_start_and_the_ones_after() {
    let pane = Pane::new();
    assert_eq!(pane.open().sizes_since(0), []);
    let sizes = [size(0, 80), size(10, 119), size(20, 56)];
    assert_eq!(pane.written(), sizes);
    let log = pane.open();
    assert_eq!(log.sizes_since(0), sizes, "after a restart");
    assert_eq!(log.sizes_since(15), [size(15, 119), size(20, 56)]);
    assert_eq!(log.sizes_since(20), [size(20, 56)]);
    assert_eq!(log.sizes_since(30), [size(30, 56)]);
}

#[test]
fn output_from_before_the_first_size_is_given_none() {
    let pane = Pane::new();
    let mut log = pane.open();
    write(&mut log, 10);
    assert!(log.note_size(size(10, 80)));
    write(&mut log, 10);
    assert_eq!(pane.open().sizes_since(0), [size(10, 80)]);
}

#[test]
fn a_window_dragged_with_no_output_leaves_one_line() {
    let pane = Pane::new();
    let mut log = pane.begun();
    for cols in 100..600 {
        assert!(log.note_size(size(10, cols)));
    }
    assert_eq!(
        pane.lines(),
        ["0 80 24"],
        "nothing was written at any of them"
    );
    // The reader is told the size the next output has, which is the last of them.
    assert_eq!(log.sizes_since(0), [size(0, 80), size(10, 599)]);
    write(&mut log, 10);
    assert_eq!(pane.lines(), ["0 80 24", "10 599 24"]);
    // Dragged away and back: the output goes on at the size it had.
    log.note_size(size(20, 80));
    assert!(log.note_size(size(20, 599)));
    write(&mut log, 10);
    assert!(!log.note_size(size(30, 599)));
    assert_eq!(pane.lines().len(), 2);
}

/// The supervisor says where a size took effect after the engine may have read past it.
#[test]
fn a_size_is_written_from_where_it_took_effect_whenever_it_is_told() {
    let pane = Pane::new();
    let mut log = pane.begun();
    assert!(log.note_size(size(4, 119)));
    // Two sizes with nothing between them: the second is what the output had.
    assert!(log.note_size(size(4, 56)));
    assert_eq!(log.sizes_since(0), [size(0, 80), size(4, 56)]);
    // No file is touched here, and the program may write nothing more: a write with no records.
    assert_eq!(pane.lines(), ["0 80 24"]);
    assert!(log.owes_size());
    append(&mut log, Vec::new());
    assert!(!log.owes_size());
    assert_eq!(pane.open().sizes_since(0), log.sizes_since(0));
    // Told of output that is not here yet, in two steps.
    log.note_size(size(12, 100));
    log.note_size(size(18, 90));
    write(&mut log, 5);
    assert_eq!(pane.lines().last().unwrap(), "12 100 24");
    write(&mut log, 5);
    let newest = [size(12, 100), size(18, 90)];
    assert!(pane.open().sizes_since(0).ends_with(&newest));
}

/// The write runs with no access to the log, which goes on being told of sizes meanwhile.
#[test]
fn a_size_told_while_a_write_is_on_its_way_is_of_the_next_write() {
    let pane = Pane::new();
    let mut log = pane.begun();
    log.note_size(size(10, 119));
    let records = |log: &Log| {
        let bytes = vec![b'x'; 10].into();
        let offset = log.next_offset();
        vec![SharedRecord::Data { offset, bytes }]
    };
    let on_its_way = log.prepare(records(&log)).unwrap();
    // One of output the write has, and one of output still to come.
    log.note_size(size(15, 56));
    log.note_size(size(20, 90));
    let told = [size(10, 119), size(15, 56), size(20, 90)];
    assert_eq!(log.sizes_since(10), told);
    on_its_way.write().unwrap();
    log.commit(&on_its_way).unwrap();
    assert_eq!(log.sizes_since(10), told);
    assert_eq!(pane.lines(), ["0 80 24", "10 119 24"]);
    assert!(log.owes_size());

    // A write that fails takes no size along: the one made again does.
    drop(log.prepare(records(&log)).unwrap());
    assert!(log.owes_size());
    write(&mut log, 10);
    assert_eq!(pane.open().sizes_since(10), told);
    assert_eq!(pane.lines().len(), 4);
}

#[test]
fn past_the_most_sizes_the_oldest_output_takes_the_size_after_it() {
    let pane = Pane::new();
    let mut log = pane.open();
    let changes = NEWEST + 3;
    for change in 0..changes {
        log.note_size(size(change as u64 * 10, 80 + change as u16));
        write(&mut log, 10);
    }
    let kept = log.sizes_since(0);
    assert_eq!(kept.len(), NEWEST);
    assert_eq!(kept[0], size(0, 80 + 3));
    let oldest_whole = changes - NEWEST + 1;
    assert_eq!(
        kept[1],
        size(oldest_whole as u64 * 10, 80 + oldest_whole as u16)
    );
    assert_eq!(pane.open().sizes_since(0), kept);
}

#[test]
fn a_line_cut_short_is_left_out_and_the_next_one_is_whole() {
    let pane = Pane::new();
    let sizes = pane.written();
    fs::write(pane.file(), "0 80 24\n10 119 24\n20 5").unwrap();
    let mut log = pane.open();
    assert_eq!(log.sizes_since(0), sizes[..2]);
    log.note_size(size(30, 90));
    write(&mut log, 10);
    assert_eq!(pane.lines(), ["0 80 24", "10 119 24", "30 90 24"]);
    // A size of output that a power loss took is not of the output that comes in its place.
    fs::write(pane.file(), "0 80 24\n900 119 24\n").unwrap();
    assert_eq!(pane.open().sizes_since(0), sizes[..1]);
}

/// The output that comes in the place of what was lost may go on at the size before it.
#[test]
fn a_line_of_lost_output_goes_with_the_next_write() {
    for (kept, sizes) in [("", vec![]), ("0 80 24\n", vec![size(0, 80)])] {
        let pane = Pane::new();
        write(&mut pane.open(), 10);
        fs::write(pane.file(), format!("{kept}15 119 24\n")).unwrap();
        write(&mut pane.open(), 10);
        assert_eq!(pane.open().sizes_since(0), sizes);
    }
}

/// Its files stay as they are for the next start (contract 07, section 5), and nobody waits for a
/// write that is always refused.
#[test]
fn a_log_that_takes_no_write_owes_no_size() {
    let pane = Pane::new();
    let mut log = pane.begun();
    log.writable = false;
    assert!(log.note_size(size(4, 119)));
    assert!(!log.owes_size());
    assert!(log.prepare(Vec::new()).is_err());
    assert_eq!(log.sizes_since(0), [size(0, 80), size(4, 119)]);
    assert_eq!(pane.lines(), ["0 80 24"]);
}

#[test]
fn a_line_with_a_size_no_terminal_is_given_ends_what_is_read() {
    let pane = Pane::new();
    let sizes = pane.written();
    let past = limits::PANE_MAX_CELLS + 1;
    for line in ["10 0 24".into(), "10 119 0".into(), format!("10 {past} 24")] {
        fs::write(pane.file(), format!("0 80 24\n{line}\n20 56 24\n")).unwrap();
        assert_eq!(pane.open().sizes_since(0), sizes[..1], "{line}");
    }
}

/// A pane of 32 MiB that is resized all day has one short file, and what it reads again is the same.
#[test]
fn a_pane_that_changes_size_without_end_keeps_a_short_file() {
    let pane = Pane::new();
    let mut log = pane.open();
    for change in 0..20 * MOST_LINES {
        let end = log.next_offset();
        log.note_size(size(end, 80 + (change % 9) as u16));
        write(&mut log, 1);
        assert!(pane.lines().len() <= MOST_LINES);
    }
    assert_eq!(pane.open().sizes_since(0), log.sizes_since(0));
    // A file longer than any the log writes is not taken in.
    let long = "0 80 24\n".repeat(MOST_LINES * LINE_BYTES);
    fs::write(pane.file(), long).unwrap();
    assert_eq!(pane.open().sizes_since(0), []);
}

#[test]
fn no_file_an_empty_one_and_one_that_is_not_text_are_history_of_no_known_size() {
    let pane = Pane::new();
    pane.written();
    let reopened = || {
        let mut log = pane.open();
        assert_eq!(log.next_offset() % 10, 0, "the output is all there");
        assert_eq!(log.sizes_since(0), []);
        // The pane goes on, and its new output has a size again.
        let end = log.next_offset();
        log.note_size(size(end, 80));
        write(&mut log, 10);
        assert_eq!(pane.open().sizes_since(0), [size(end, 80)]);
    };
    fs::write(pane.file(), "").unwrap();
    reopened();
    let unread = [0xff, 0xfe, 0];
    fs::write(pane.file(), unread).unwrap();
    write(&mut pane.open(), 10);
    let kept = fs::read(pane.file()).unwrap();
    assert_eq!(kept, unread, "a read that failed is no reason to write");
    reopened();
    fs::remove_file(pane.file()).unwrap();
    reopened();
}

#[test]
fn a_file_that_can_neither_be_read_nor_written_stops_nothing() {
    let pane = Pane::new();
    pane.written();
    fs::remove_file(pane.file()).unwrap();
    fs::create_dir(pane.file()).unwrap();
    let mut log = pane.open();
    assert_eq!(log.sizes_since(0), []);
    log.note_size(size(30, 80));
    write(&mut log, 10);
    assert_eq!(log.next_offset(), 40);
    assert_eq!(log.sizes_since(0), [size(30, 80)], "kept in memory");
}

#[test]
fn the_sizes_go_with_the_segments_they_are_of() {
    let pane = Pane::new();
    let record = limits::TERMINAL_PAYLOAD_BYTES;
    let whole = (limits::PANE_RETENTION_BYTES / record) as u64;
    let mut log = pane.noted_at([0, 1, whole - 4], |log, index, from| {
        log.note_size(size(from, [80, 119, 90][index]))
    });
    assert_eq!(log.first_offset(), 0);
    assert_eq!(pane.lines().len(), 2);
    while log.first_offset() == 0 {
        write(&mut log, record);
    }
    // The first segment went, and with it the first size. The second is still in force.
    let kept =
        [(1, 119), (whole - 4, 90)].map(|(at, cols)| format!("{} {cols} 24", at * record as u64));
    assert_eq!(pane.lines(), kept);
    assert_eq!(pane.open().sizes_since(0), log.sizes_since(0));
    while log.first_offset() <= whole * record as u64 {
        write(&mut log, record);
    }
    assert_eq!(pane.lines(), kept[1..]);
}

/// The log of an engine from before the sizes reads the segments only, and so does this one: the
/// sizes add no file with a segment's name, and nothing to a segment.
#[test]
fn a_log_with_sizes_has_the_segments_it_would_have_without_them() {
    let (with, without) = (Pane::new(), Pane::new());
    with.written();
    let mut log = without.open();
    for _ in 0..3 {
        write(&mut log, 10);
    }
    let segments = |pane: &Pane| -> Vec<(String, Vec<u8>)> {
        let mut found: Vec<_> = fs::read_dir(&pane.0)
            .unwrap()
            .map(|entry| entry.unwrap())
            .map(|entry| (entry.file_name().into_string().unwrap(), entry.path()))
            .filter(|(name, _)| name != FILE)
            .map(|(name, path)| (name, fs::read(path).unwrap()))
            .collect();
        found.sort();
        found
    };
    assert_eq!(segments(&with), segments(&without));
}

#[cfg(unix)]
#[test]
fn only_the_owner_reads_the_sizes_and_no_link_is_followed() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let pane = Pane::new();
    pane.written();
    let mode = fs::metadata(pane.file()).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
    let elsewhere = pane.0.join("elsewhere");
    fs::write(&elsewhere, "0 80 24\n").unwrap();
    fs::remove_file(pane.file()).unwrap();
    symlink(&elsewhere, pane.file()).unwrap();
    let mut log = pane.open();
    assert_eq!(log.sizes_since(0), []);
    log.note_size(size(30, 90));
    write(&mut log, 10);
    assert_eq!(fs::read_to_string(elsewhere).unwrap(), "0 80 24\n");
}

#[test]
fn the_modes_are_kept_over_a_reopen_and_dropped_with_their_segments() {
    let pane = Pane::new();
    let record = limits::TERMINAL_PAYLOAD_BYTES as u64;
    let last = limits::PANE_RETENTION_BYTES as u64 / record - 4;
    let modes = |at: u64, set| Modes {
        from: at * record,
        set,
    };
    let noted = [modes(0, 1), modes(1, 5), modes(last, 9)];
    let mut log = pane.noted_at([0, 1, last], |log, index, _| log.note_modes(noted[index]));
    write(&mut log, record as usize);
    assert_eq!(log.first_offset(), 0);
    assert_eq!(pane.open().modes_since(0), noted);
    assert_eq!(pane.open().modes_since(record), noted[1..]);
    while log.first_offset() == 0 {
        write(&mut log, record as usize);
    }
    let kept: String = noted[1..].iter().map(Modes::format_line).collect();
    assert_eq!(fs::read_to_string(pane.0.join(Modes::FILE)).unwrap(), kept);
    assert_eq!(pane.open().modes_since(0), log.modes_since(0));
}
