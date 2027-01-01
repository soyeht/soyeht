use crate::{Error, Result};
use soyeht_platform::{
    fs::{OpenOptionsPrivateExt, sync_directory},
    hold_cost::{self, Cost},
};
use soyeht_protocol::limits;
use std::collections::{BTreeSet, VecDeque};
use std::fs::{File, OpenOptions};
use std::io::{self, ErrorKind, Read, Seek, SeekFrom};
use std::ops::Deref;
use std::path::{Path, PathBuf};
use std::sync::Arc;

mod append;
mod restore;
mod sizes;
pub use append::Append;
pub use restore::{Damage, KEPT_SET_ASIDE, remove_set_aside};
use sizes::Notes;
pub use sizes::{Modes, Size};

/// Makes the writes of this thread fail as on a disk that fills up, part way through a file.
/// Compiled only with `test-support`.
#[cfg(feature = "test-support")]
pub mod full_disk {
    use std::cell::Cell;

    thread_local! {
        static ROOM: Cell<Option<usize>> = const { Cell::new(None) };
    }

    /// The bytes the disk still takes, or `None` for a disk that takes them all.
    pub fn leave(room: Option<usize>) {
        ROOM.set(room);
    }

    /// How much of a write of `size` bytes fits, when not all of it does.
    pub(super) fn room_for(size: usize) -> Option<usize> {
        let room = ROOM.get()?;
        ROOM.set(Some(room.saturating_sub(size)));
        (room < size).then_some(room)
    }
}

/// Makes the reads of one segment file of this thread's logs fail as on a disk that is busy, which
/// says nothing of the file. Compiled only with `test-support`.
#[cfg(feature = "test-support")]
pub mod busy_disk {
    use std::{cell::Cell, io};

    thread_local! {
        static REFUSED: Cell<Option<u64>> = const { Cell::new(None) };
    }

    /// The number of the file the disk does not read, or `None` for a disk that reads them all.
    pub fn refuse(number: Option<u64>) {
        REFUSED.set(number);
    }

    pub(super) fn read(number: u64) -> io::Result<()> {
        if REFUSED.get() == Some(number) {
            return Err(io::ErrorKind::ResourceBusy.into());
        }
        Ok(())
    }
}

/// Makes the disk flush of a segment wait or fail, as on a busy machine or a broken disk, so a
/// test can show what waits for it. Compiled only with `test-support`.
#[cfg(feature = "test-support")]
pub mod slow_disk {
    use std::path::PathBuf;
    use std::sync::OnceLock;
    use std::sync::atomic::{AtomicBool, Ordering};

    static HOLD: OnceLock<PathBuf> = OnceLock::new();
    static FAILING: AtomicBool = AtomicBool::new(false);

    /// Makes every flush fail, as a disk that refuses a write does.
    pub fn fail(on: bool) {
        FAILING.store(on, Ordering::Relaxed);
    }

    pub fn failing() -> bool {
        FAILING.load(Ordering::Relaxed)
    }

    /// From now on the disk does not answer while the file `marker` exists.
    pub fn hold_while(marker: PathBuf) {
        // A program has one data directory and so one marker.
        HOLD.get_or_init(|| marker);
    }

    /// Waits while the disk is held; `what` is what waits for it (`Held::reached`).
    pub fn wait(what: &str) {
        if let Some(marker) = HOLD.get() {
            soyeht_platform::testing::wait_while_held(marker, what);
        }
    }
}

/// Flushes a segment to the disk. On macOS this is a full flush of the drive, which takes
/// seconds when the machine writes a lot.
#[cfg_attr(not(feature = "test-support"), allow(unused_variables))]
fn flush_to_disk(file: &File, path: &Path) -> io::Result<()> {
    #[cfg(feature = "test-support")]
    {
        slow_disk::wait("flush");
        if slow_disk::failing() {
            return Err(io::Error::other("the disk refused the flush"));
        }
    }
    file.sync_all()?;
    #[cfg(feature = "test-support")]
    crate::test_support::segment_flushed(path);
    Ok(())
}

/// Flushes the entries of a directory (created and removed segments).
fn flush_directory(directory: &Path) -> io::Result<()> {
    #[cfg(feature = "test-support")]
    slow_disk::wait("flush");
    sync_directory(directory)?;
    #[cfg(feature = "test-support")]
    crate::test_support::segment_flushed(directory);
    Ok(())
}

const MAGIC: &[u8; 8] = b"SOYPT001";
const HEADER: usize = 13;
const CHECKSUM: usize = 4;

/// One stretch of a pane's output. `B` is how the bytes are held: owned by default, or behind a
/// shared pointer when a caller keeps the record in memory and writes it to the log too.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Record<B = Vec<u8>> {
    Data { offset: u64, bytes: B },
    Gap { from: u64, to: u64 },
}

/// A record whose bytes the screen's memory, the log and a capture share.
pub type SharedRecord = Record<Arc<Vec<u8>>>;

impl SharedRecord {
    /// What of it lies past `written`, if any does.
    pub fn after(self, written: u64) -> Option<Self> {
        if self.end() <= written {
            return None;
        }
        Some(match self {
            Self::Data { offset, bytes } if offset < written => Self::Data {
                offset: written,
                bytes: Arc::new(bytes[(written - offset) as usize..].to_vec()),
            },
            Self::Gap { from, to } => Self::Gap {
                from: from.max(written),
                to,
            },
            whole => whole,
        })
    }
}

impl From<Record> for SharedRecord {
    fn from(record: Record) -> Self {
        match record {
            Record::Data { offset, bytes } => Self::Data {
                offset,
                bytes: Arc::new(bytes),
            },
            Record::Gap { from, to } => Self::Gap { from, to },
        }
    }
}

impl<B: Deref> Record<B>
where
    B::Target: AsRef<[u8]>,
{
    pub fn from(&self) -> u64 {
        match self {
            Self::Data { offset, .. } => *offset,
            Self::Gap { from, .. } => *from,
        }
    }
    pub fn end(&self) -> u64 {
        match self {
            Self::Data { offset, bytes } => offset.saturating_add((**bytes).as_ref().len() as u64),
            Self::Gap { to, .. } => *to,
        }
    }
}

#[derive(Clone)]
struct Entry {
    file: u64,
    position: u64,
    from: u64,
    end: u64,
    /// It is a gap, which is all there is to know of it.
    gap: bool,
}
struct Segment {
    number: u64,
    size: u64,
}

pub struct Log {
    directory: PathBuf,
    segments: VecDeque<Segment>,
    index: VecDeque<Entry>,
    next: u64,
    /// Segments that hold records written but not yet flushed (see `prepare`).
    unsynced: BTreeSet<u64>,
    /// A segment was created or removed since the directory was last flushed.
    directory_unsynced: bool,
    /// Segments retention let go of whose files the next write removes.
    expired: Vec<u64>,
    /// The newest segment a write was prepared for. Past the last one of the log, its file is what a
    /// write that was never taken in may have left.
    attempted: u64,
    /// The sizes the output was written at (ADR 0224).
    sizes: Notes<Size>,
    /// The terminal modes in force across the output.
    modes: Notes<Modes>,
    pub recovered_truncated_tail: bool,
    /// What was damaged in the files, or kept them from being written (see [`Log::is_writable`]).
    pub damage: Option<Damage>,
    writable: bool,
    keeps_set_aside: bool,
}

/// The segment files whose newest records are written but not flushed. Flushing them takes as
/// long as the disk takes, so it is done off any lock that readers of the log share.
pub struct Unsynced {
    files: Vec<(u64, PathBuf)>,
    /// The log's directory, when a segment was created or removed since it was last flushed.
    directory: Option<PathBuf>,
}

impl Unsynced {
    pub fn flush(&self) -> Result<()> {
        for (_, path) in &self.files {
            match OpenOptions::new().write(true).open_no_follow(path) {
                Ok(file) => flush_to_disk(&file, path)?,
                // Retention removed the segment: there is nothing left to flush.
                Err(error) if error.kind() == ErrorKind::NotFound => {}
                Err(error) => return Err(error.into()),
            }
        }
        if let Some(directory) = &self.directory {
            flush_directory(directory)?;
        }
        Ok(())
    }
}

/// The most records one read returns: it opens a file for each.
const READ_RECORDS: usize = 256;

fn filename(number: u64) -> String {
    format!("{number:016x}.pty")
}

impl Log {
    pub fn next_offset(&self) -> u64 {
        self.next
    }
    pub fn first_offset(&self) -> u64 {
        self.index
            .front()
            .map(|entry| entry.from)
            .unwrap_or(self.next)
    }

    pub fn align_forward(&self, offset: u64) -> u64 {
        self.index
            .iter()
            .find(|entry| entry.from >= offset)
            .map(|entry| entry.from)
            .unwrap_or(self.next)
    }

    /// Where the record that holds `from` ends.
    pub fn record_end(&self, from: u64) -> Option<u64> {
        let entry = self.index.iter().find(|entry| entry.end > from)?;
        Some(entry.end)
    }

    /// The first offset in a segment file strictly after the one holding `from`.
    pub fn next_segment_offset(&self, from: u64) -> Option<u64> {
        let file = self.index.iter().find(|entry| entry.end > from)?.file;
        self.index
            .iter()
            .find(|entry| entry.file > file)
            .map(|entry| entry.from)
    }

    /// The flush owed for the records `commit` took in, once.
    pub fn take_unsynced(&mut self) -> Option<Unsynced> {
        if self.unsynced.is_empty() && !self.directory_unsynced {
            return None;
        }
        let files = std::mem::take(&mut self.unsynced)
            .into_iter()
            .map(|number| (number, self.directory.join(filename(number))))
            .collect();
        let directory =
            std::mem::take(&mut self.directory_unsynced).then(|| self.directory.clone());
        Some(Unsynced { files, directory })
    }

    /// Owes the flush again, when the one `take_unsynced` handed out failed.
    pub fn restore_unsynced(&mut self, unsynced: &Unsynced) {
        self.directory_unsynced |= unsynced.directory.is_some();
        for (number, _) in &unsynced.files {
            if self
                .segments
                .iter()
                .any(|segment| segment.number == *number)
            {
                self.unsynced.insert(*number);
            }
        }
    }

    /// Notes that the output from `size.from` on is written at this size. False when the log
    /// already said so. It touches no file: the write of the first output of that size takes it
    /// along (see [`Log::prepare`]).
    pub fn note_size(&mut self, size: Size) -> bool {
        self.sizes.note(size)
    }

    /// Whether the log holds output of a size or mode set its files do not say. The next write
    /// says it, and one with no records does. A log that takes no write owes none.
    pub fn owes_size(&self) -> bool {
        self.is_writable() && (self.sizes.owes(self.next) || self.modes.owes(self.next))
    }

    /// The sizes the output from `from` on was written at, oldest first: the one in force there,
    /// and the ones after it. Output before the first is of a size nobody noted.
    pub fn sizes_since(&self, from: u64) -> Vec<Size> {
        self.sizes.since(from)
    }

    /// Notes that the output from `modes.from` on has these terminal modes in force. False when
    /// the log already said so.
    pub fn note_modes(&mut self, modes: Modes) -> bool {
        self.modes.note(modes)
    }

    /// The terminal modes in force from `from` on, oldest first: the one in force there, and the
    /// ones after it.
    pub fn modes_since(&self, from: u64) -> Vec<Modes> {
        self.modes.since(from)
    }

    pub fn read(&self, from: u64, to: u64, maximum: usize) -> Result<Vec<Record>> {
        hold_cost::timed(Cost::Segment, || self.reader(from, to, maximum)?.read())
    }

    /// What a read of `maximum` bytes of the persisted records from `from` up to `to` needs,
    /// copied out of the log: the read is then done with no lock held, since it opens a file for
    /// each record and the disk may take as long as it takes.
    pub fn reader(&self, from: u64, to: u64, maximum: usize) -> Result<Reader> {
        if from < self.first_offset() || from > to || to > self.next {
            return Err(Error::CursorOutOfRange);
        }
        Ok(Reader {
            directory: self.directory.clone(),
            entries: self
                .index
                .iter()
                .filter(|e| e.end > from && e.from < to)
                .take(READ_RECORDS)
                .cloned()
                .collect(),
            from,
            to,
            maximum,
        })
    }
}

/// The records of one read of a [`Log`], taken with [`Log::reader`].
pub struct Reader {
    directory: PathBuf,
    entries: Vec<Entry>,
    from: u64,
    to: u64,
    maximum: usize,
}

impl Reader {
    /// Reads the records. A segment that retention removed meanwhile is an error.
    pub fn read(self) -> Result<Vec<Record>> {
        let (from, to) = (self.from, self.to);
        let mut output = Vec::new();
        let mut remaining = self.maximum;
        for entry in &self.entries {
            if remaining == 0 {
                break;
            }
            let record = if entry.gap {
                Record::Gap {
                    from: entry.from,
                    to: entry.end,
                }
            } else {
                let mut file = File::open(self.directory.join(filename(entry.file)))?;
                file.seek(SeekFrom::Start(entry.position))?;
                read_record(&mut file)?
            };
            match record {
                Record::Data { offset, bytes } => {
                    let start = from.saturating_sub(offset) as usize;
                    let end = bytes
                        .len()
                        .min((to - offset) as usize)
                        .min(start.saturating_add(remaining));
                    remaining -= end - start;
                    output.push(Record::Data {
                        offset: offset + start as u64,
                        bytes: bytes[start..end].to_vec(),
                    });
                }
                Record::Gap {
                    from: gap_from,
                    to: gap_to,
                } => output.push(Record::Gap {
                    from: from.max(gap_from),
                    to: to.min(gap_to),
                }),
            }
        }
        Ok(output)
    }
}

fn read_record(reader: &mut File) -> Result<Record> {
    let mut header = [0; HEADER];
    reader.read_exact(&mut header)?;
    let offset = u64::from_be_bytes(
        header[1..9]
            .try_into()
            .map_err(|_| Error::MalformedRecordOffset)?,
    );
    let length = u32::from_be_bytes(
        header[9..13]
            .try_into()
            .map_err(|_| Error::MalformedRecordLength)?,
    ) as usize;
    if length > limits::TERMINAL_PAYLOAD_BYTES || (header[0] == 1 && length != 8) || header[0] > 1 {
        return Err(Error::InvalidRecordLayout);
    }
    if header[0] == 0 && offset.checked_add(length as u64).is_none() {
        return Err(Error::TerminalOffsetOverflow);
    }
    let mut payload = vec![0; length];
    reader.read_exact(&mut payload)?;
    let mut checksum = [0; CHECKSUM];
    reader.read_exact(&mut checksum)?;
    let mut digest = crc32fast::Hasher::new();
    digest.update(&header);
    digest.update(&payload);
    if digest.finalize() != u32::from_be_bytes(checksum) {
        return Err(Error::SegmentChecksumMismatch);
    }
    let record = if header[0] == 0 {
        Record::Data {
            offset,
            bytes: payload,
        }
    } else {
        Record::Gap {
            from: offset,
            to: u64::from_be_bytes(payload.try_into().map_err(|_| Error::MalformedGap)?),
        }
    };
    if record.end() <= record.from() {
        return Err(Error::InvalidRecordInterval);
    }
    Ok(record)
}
