//! Writing records to a pane's segment files in three steps, so the disk is never waited for by
//! who holds the log: [`Log::prepare`] gives each record its place, [`Append::write`] does all the
//! work on files with no access to the log, and [`Log::commit`] takes the result in. Until the
//! commit the records are not the log's: whoever queued them keeps them readable, and a write that
//! failed, or stopped half way, is prepared again and overwrites what it left.

use super::{
    CHECKSUM, Entry, Error, HEADER, Log, MAGIC, Record, Result, Segment, SharedRecord, filename,
    sizes,
};
use soyeht_platform::{fs::OpenOptionsPrivateExt, hold_cost};
use soyeht_protocol::limits;
use std::{
    fs::{self, File, OpenOptions},
    io::{self, ErrorKind, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    sync::{Mutex, PoisonError},
};

/// A write prepared on a log whose files could not be opened or settled at start (for example on a
/// full disk). Off the lock, [`Reopen::write`] tries [`Log::open`] again and, once writable,
/// appends the queued records so [`Log::commit`] replaces the unwritable log with the recovered
/// one.
struct Reopen {
    records: Vec<SharedRecord>,
    sizes: Vec<super::Size>,
    modes: Vec<super::Modes>,
    recovered: Mutex<Option<Log>>,
}

/// Records with their place in the segment files, ready to be written with no lock held.
pub struct Append {
    directory: PathBuf,
    /// Where the log ended, which is where the first record goes on.
    from: u64,
    /// Segments retention let go of, whose files go before the new records are written.
    expired: Vec<u64>,
    /// Segments past the first one written, newest first, whose files a write that failed may have
    /// left. They go before a byte changes: a file is there only while the one before it is
    /// whole, so whoever opens the log finds a torn record in the newest file or nowhere.
    leftovers: Vec<u64>,
    parts: Vec<Part>,
    /// What the write changes in the sizes the output was written at.
    sizes: Option<sizes::Change<super::Size>>,
    /// What the write changes in the terminal modes of the output.
    modes: Option<sizes::Change<super::Modes>>,
    /// Present when the log was not writable at prepare time and must reopen off the lock first.
    reopen: Option<Reopen>,
}

/// The records one write puts in one segment file.
struct Part {
    number: u64,
    /// The write creates the file.
    creates: bool,
    /// Where the first record goes: what the file holds from there on is of a write that failed.
    start: u64,
    end: u64,
    records: Vec<(Entry, SharedRecord)>,
}

impl Log {
    /// Gives `records`, which go on from the end of the log, their place in the segment files.
    /// Retention is applied here: what it lets go of is not read any more, and the write removes
    /// its files. The records are the log's once [`Log::commit`] has the write that succeeded.
    /// The sizes of that output go with it (ADR 0224). With no records the write says the ones the
    /// log owes (see [`Log::owes_size`]).
    /// A log whose files were not writable at start prepares a reopen so the write tries again off
    /// the lock and recovers once there is room.
    pub fn prepare(&mut self, records: Vec<SharedRecord>) -> Result<Append> {
        if !self.is_writable() {
            if records.is_empty() {
                return Err(Error::SegmentsNotWritable);
            }
            return self.prepare_reopen(records);
        }
        let mut parts: Vec<Part> = Vec::new();
        let mut open = self.segments.back().map(|last| (last.number, last.size));
        let mut next = self.next;
        for record in records {
            if record.from() != next || record.end() <= record.from() {
                return Err(Error::InvalidTerminalRecord);
            }
            let size = encoded_size(&record)?;
            let fits = open.filter(|(_, used)| used + size <= limits::SEGMENT_BYTES as u64);
            let (number, position) = fits.unwrap_or_else(|| {
                let number = open.map_or(0, |(last, _)| last + 1);
                (number, MAGIC.len() as u64)
            });
            if parts.last().is_none_or(|part| part.number != number) {
                parts.push(Part {
                    number,
                    creates: fits.is_none(),
                    start: position,
                    end: position,
                    records: Vec::new(),
                });
            }
            let part = parts.last_mut().ok_or(Error::SegmentIndexMissing)?;
            next = record.end();
            let entry = Entry {
                file: number,
                position,
                from: record.from(),
                end: next,
                gap: matches!(record, Record::Gap { .. }),
            };
            part.records.push((entry, record));
            part.end = position + size;
            open = Some((number, part.end));
        }
        self.expire(&parts);
        let first = parts.first().map_or(self.attempted, |part| part.number);
        let leftovers = (first + 1..=self.attempted).rev().collect();
        self.attempted = parts
            .last()
            .map_or(first, |part| part.number.max(self.attempted));
        Ok(Append {
            directory: self.directory.clone(),
            from: self.next,
            sizes: self.sizes.prepare(self.first_offset(), next),
            modes: self.modes.prepare(self.first_offset(), next),
            expired: self.expired.clone(),
            leftovers,
            parts,
            reopen: None,
        })
    }

    fn prepare_reopen(&self, records: Vec<SharedRecord>) -> Result<Append> {
        let mut next = self.next;
        for record in &records {
            if record.from() != next || record.end() <= record.from() {
                return Err(Error::InvalidTerminalRecord);
            }
            encoded_size(record)?;
            next = record.end();
        }
        Ok(Append {
            directory: self.directory.clone(),
            from: self.next,
            expired: Vec::new(),
            leftovers: Vec::new(),
            parts: Vec::new(),
            sizes: None,
            modes: None,
            reopen: Some(Reopen {
                records,
                sizes: self.sizes.waiting(),
                modes: self.modes.waiting(),
                recovered: Mutex::new(None),
            }),
        })
    }

    /// Lets go of the oldest segments that `parts` leaves no room for.
    fn expire(&mut self, parts: &[Part]) {
        let added: u64 = parts
            .iter()
            .map(|part| part.end - if part.creates { 0 } else { part.start })
            .sum();
        let held: u64 = self.segments.iter().map(|segment| segment.size).sum();
        let mut total = held + added;
        while total > limits::PANE_RETENTION_BYTES as u64 && self.segments.len() > 1 {
            let Some(oldest) = self.segments.pop_front() else {
                break;
            };
            total -= oldest.size;
            while self
                .index
                .front()
                .is_some_and(|entry| entry.file == oldest.number)
            {
                self.index.pop_front();
            }
            self.unsynced.remove(&oldest.number);
            self.expired.push(oldest.number);
        }
    }

    /// Takes in the records of a write that succeeded: they are read from the disk from here on,
    /// and owe their flush (see [`Log::take_unsynced`]). One write at a time: a write prepared
    /// before another was taken in is refused.
    pub fn commit(&mut self, append: &Append) -> Result<()> {
        if append.from != self.next {
            return Err(Error::InvalidTerminalRecord);
        }
        if let Some(reopen) = &append.reopen {
            let Some(mut recovered) = reopen
                .recovered
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .take()
            else {
                return Err(Error::SegmentsNotWritable);
            };
            // Keep any size or mode set noted while the reopen write ran off the lock.
            for size in self.sizes.waiting() {
                if !reopen.sizes.contains(&size) {
                    recovered.note_size(size);
                }
            }
            for modes in self.modes.waiting() {
                if !reopen.modes.contains(&modes) {
                    recovered.note_modes(modes);
                }
            }
            *self = recovered;
            return Ok(());
        }
        for part in &append.parts {
            match self.segments.back_mut().filter(|_| !part.creates) {
                Some(last) => last.size = part.end,
                None => self.segments.push_back(Segment {
                    number: part.number,
                    size: part.end,
                }),
            }
            self.unsynced.insert(part.number);
            for (entry, _) in &part.records {
                self.next = entry.end;
                self.index.push_back(entry.clone());
            }
        }
        self.directory_unsynced |= append.changes_directory();
        self.expired.clear();
        if let Some(last) = append.parts.last() {
            self.attempted = last.number;
        }
        if let Some(change) = &append.sizes {
            self.sizes.commit(change);
        }
        if let Some(change) = &append.modes {
            self.modes.commit(change);
        }
        Ok(())
    }
}

impl Append {
    /// Writes the records to the segment files without flushing them. It waits for the disk as
    /// long as the disk takes, so a thread that holds a lock is refused.
    pub fn write(&self) -> Result<()> {
        if hold_cost::is_holding() {
            return Err(Error::SegmentWriteUnderLock);
        }
        if let Some(reopen) = &self.reopen {
            return reopen.write(&self.directory, self.from);
        }
        for number in self.expired.iter().chain(&self.leftovers) {
            match fs::remove_file(self.directory.join(filename(*number))) {
                Ok(()) => {}
                // A write that failed had removed the file, or had not got as far as making it.
                Err(error) if error.kind() == ErrorKind::NotFound => {}
                Err(error) => return Err(error.into()),
            }
        }
        for part in &self.parts {
            part.write(&self.directory)?;
        }
        // Last, so nothing that is made again writes a line twice.
        if let Some(sizes) = &self.sizes {
            sizes.write();
        }
        if let Some(modes) = &self.modes {
            modes.write();
        }
        Ok(())
    }

    /// Whether the write creates or removes a file.
    fn changes_directory(&self) -> bool {
        !self.expired.is_empty()
            || !self.leftovers.is_empty()
            || self.parts.iter().any(|part| part.creates)
    }
}

impl Reopen {
    fn write(&self, directory: &Path, from: u64) -> Result<()> {
        let mut log = Log::open(directory)?;
        if !log.is_writable() {
            return Err(Error::SegmentsNotWritable);
        }
        for size in &self.sizes {
            log.note_size(*size);
        }
        for modes in &self.modes {
            log.note_modes(*modes);
        }
        let mut records = Vec::with_capacity(self.records.len() + 1);
        if log.next < from {
            records.push(Record::Gap {
                from: log.next,
                to: from,
            });
        }
        // The disk may have the first of them: a try before this one wrote them before the disk was
        // full again, or they were in a file that could not be read at start.
        let written = log.next;
        records.extend((self.records.iter().cloned()).filter_map(|record| record.after(written)));
        if !records.is_empty() || log.owes_size() {
            let append = log.prepare(records)?;
            append.write()?;
            log.commit(&append)?;
        }
        *self
            .recovered
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(log);
        Ok(())
    }
}

impl Part {
    fn write(&self, directory: &Path) -> Result<()> {
        // A segment starts with its header, which a write that creates one puts there.
        let start = if self.creates { 0 } else { self.start };
        let mut bytes = Vec::with_capacity((self.end - start) as usize);
        if self.creates {
            bytes.extend_from_slice(MAGIC);
        }
        for (_, record) in &self.records {
            encode(record, &mut bytes);
        }
        let path = directory.join(filename(self.number));
        let mut options = OpenOptions::new();
        options.write(true);
        if self.creates {
            // The file is there when an earlier write of these records failed.
            options.create(true).truncate(false).owner_only();
        }
        let mut file = options.open_no_follow(&path)?;
        file.set_len(start)?;
        file.seek(SeekFrom::Start(start))?;
        Ok(put(&mut file, &bytes)?)
    }
}

pub(super) fn put(file: &mut File, bytes: &[u8]) -> io::Result<()> {
    #[cfg(feature = "test-support")]
    if let Some(room) = super::full_disk::room_for(bytes.len()) {
        file.write_all(&bytes[..room])?;
        return Err(ErrorKind::StorageFull.into());
    }
    file.write_all(bytes)
}

/// The size of a gap in a segment file.
pub(super) const GAP_SIZE: u64 = (HEADER + size_of::<u64>() + CHECKSUM) as u64;

/// The size of `record` in a segment file.
fn encoded_size(record: &SharedRecord) -> Result<u64> {
    let payload = match record {
        Record::Data { offset, bytes }
            if bytes.len() <= limits::TERMINAL_PAYLOAD_BYTES
                && offset.checked_add(bytes.len() as u64).is_some() =>
        {
            bytes.len()
        }
        Record::Gap { .. } => return Ok(GAP_SIZE),
        Record::Data { .. } => return Err(Error::TerminalRecordTooLarge),
    };
    Ok((HEADER + payload + CHECKSUM) as u64)
}

pub(super) fn encode(record: &SharedRecord, into: &mut Vec<u8>) {
    let start = into.len();
    let gap_end;
    let (kind, payload): (u8, &[u8]) = match record {
        Record::Data { bytes, .. } => (0, bytes),
        Record::Gap { to, .. } => {
            gap_end = to.to_be_bytes();
            (1, &gap_end)
        }
    };
    into.push(kind);
    into.extend_from_slice(&record.from().to_be_bytes());
    into.extend_from_slice(&(payload.len() as u32).to_be_bytes());
    into.extend_from_slice(payload);
    let checksum = crc32fast::hash(&into[start..]);
    into.extend_from_slice(&checksum.to_be_bytes());
}
