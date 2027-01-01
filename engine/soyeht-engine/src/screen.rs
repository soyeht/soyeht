use crate::errors::{self, Result};
use soyeht_protocol::limits;
use soyeht_store::segments::{Damage, Log, Reader, Record, SharedRecord, Size, Unsynced};
use std::{collections::VecDeque, path::Path, sync::Arc};

mod damage;
mod modes;
mod recorder;
mod shown;
#[cfg(test)]
mod written;
pub use recorder::Recorder;
pub use shown::{GaveUp, Look};

/// A record kept in memory: the output bytes are shared with what writes them to the disk, so a
/// clone is cheap.
type LiveRecord = SharedRecord;

/// The records a screen keeps in memory at most, so a terminal of tiny records holds bounded memory.
const LIVE_RECORDS: usize = 1024;

/// The most a record in memory of a pane that does not record grows to by taking in the short
/// records that follow it. Two neighbours that are not merged hold more than this together, so
/// `LIVE_RECORDS` records hold more than `TAIL_BYTES` whatever size the pty hands its output over
/// in, and the count never cuts a tail short. It is far below `TERMINAL_PAYLOAD_BYTES`, so a
/// record is still one frame at most.
const MERGED_RECORD_BYTES: usize = limits::TAIL_BYTES / (LIVE_RECORDS / 2);

/// The records one read of the supervisor adds at most: the output, after the gap before it.
const RECORDS_OF_A_READ: usize = 2;

pub struct Screen {
    /// The pane's output on the disk, and what waits to be written there. `None` once the pane is
    /// closed (see [`Screen::release`]).
    disk: Option<Recorder>,
    live: VecDeque<LiveRecord>,
    live_bytes: usize,
    next: u64,
    /// Where the output starts whose flush was not handed out ([`Screen::take_durable`]), or whose
    /// acknowledgement the supervisor did not take.
    acknowledged: u64,
    /// Where the output ends whose flush this engine did, or 0: files of an engine before it can owe
    /// theirs.
    flushed: u64,
    /// Whether the person has the output recorded. It is not while the files take no write
    /// (see [`Screen::records`]).
    pub recording: bool,
    /// The pane's folder has damaged files set aside, which go with the pane.
    keeps_damaged_files: bool,
    modes: modes::Scanner,
    /// Where the output was when the program was last asked to draw its whole screen.
    pub(crate) redrawn: u64,
}

/// What one slice of a replay is read from: the memory of the screen, read already, or the
/// disk, read by whoever holds the [`Reader`] with no lock.
pub enum ReplayRead {
    Ready(Vec<Record>),
    Disk(Reader),
}

/// Output a screen holds that the supervisor may drop once its flush to the disk is done.
pub struct Durable {
    unsynced: Option<Unsynced>,
    /// Where this output starts: what is before it was handed out before.
    from: u64,
    /// The end of the output the flush makes safe.
    pub through: u64,
}

impl Durable {
    /// Whether there is a flush to wait for. Output that was never written to the disk
    /// (recording is off) is safe to acknowledge at once.
    pub fn pending(&self) -> bool {
        self.unsynced.is_some()
    }

    /// Waits for the disk. Call it off the Core lock.
    pub fn flush(&self) -> Result<()> {
        match &self.unsynced {
            Some(unsynced) => unsynced.flush().map_err(errors::storage),
            None => Ok(()),
        }
    }
}

fn data_bytes(record: &LiveRecord) -> usize {
    match record {
        LiveRecord::Data { bytes, .. } => bytes.len(),
        LiveRecord::Gap { .. } => 0,
    }
}

fn closed_screen() -> errors::Error {
    errors::internal("A closed pane keeps no output")
}

impl Screen {
    pub fn open(directory: &Path, recording: bool) -> Result<Self> {
        Ok(Self::over(Log::open(directory)?, recording))
    }

    /// The screen of a pane whose folder cannot be used: its output is kept in memory only.
    pub fn in_memory(directory: &Path, recording: bool) -> Self {
        Self::over(Log::unwritable(directory), recording)
    }

    fn over(disk: Log, recording: bool) -> Self {
        let modes = modes::Scanner::from_log(&disk);
        Self {
            next: disk.next_offset(),
            acknowledged: disk.next_offset(),
            flushed: 0,
            keeps_damaged_files: disk.keeps_set_aside(),
            disk: Some(Recorder::new(disk)),
            live: VecDeque::new(),
            live_bytes: 0,
            recording,
            modes,
            redrawn: 0,
        }
    }

    /// The screen of a pane that is already closed: it holds no output and never takes any.
    pub fn closed() -> Self {
        Self {
            disk: None,
            live: VecDeque::new(),
            live_bytes: 0,
            next: 0,
            acknowledged: 0,
            flushed: 0,
            recording: false,
            keeps_damaged_files: false,
            modes: modes::Scanner::new(0),
            redrawn: 0,
        }
    }

    /// What was damaged in the files of the pane when they were opened.
    pub fn damage(&self) -> Option<&Damage> {
        self.log()?.damage.as_ref()
    }

    /// Whether the output goes to the disk.
    pub fn records(&self) -> bool {
        self.recording && self.log().is_some_and(Log::is_writable)
    }

    /// Whether the pane's folder has damaged files that are still to be removed; asked once, by who
    /// removes them.
    pub fn take_damaged_files(&mut self) -> bool {
        std::mem::take(&mut self.keeps_damaged_files)
    }

    /// Lets go of everything the screen holds in memory (the tail and the index of the segment
    /// files) once its pane is closed. Nothing reads the output of a closed pane again, and
    /// the segment files stay on the disk. Output that waits to be written there is returned, for
    /// the writer to finish.
    pub fn release(&mut self) -> Option<Recorder> {
        self.live = VecDeque::new();
        self.live_bytes = 0;
        self.disk.take().filter(Recorder::has_waiting)
    }

    /// Notes the size the output from `size.from` on is written at. False when nothing changed, as
    /// for a closed pane.
    pub(crate) fn note_size(&mut self, size: Size) -> bool {
        self.disk
            .as_mut()
            .is_some_and(|disk| disk.log.note_size(size))
    }

    /// The sizes the output from `from` on was written at, oldest first.
    pub(crate) fn sizes_since(&self, from: u64) -> Vec<Size> {
        self.log()
            .map_or_else(Vec::new, |log| log.sizes_since(from))
    }

    /// The bytes of output held in memory.
    #[cfg(test)]
    pub(crate) fn held_bytes(&self) -> usize {
        self.live_bytes
    }

    pub fn next_offset(&self) -> u64 {
        self.next
    }
    pub fn first_offset(&self) -> u64 {
        let on_disk = self
            .log()
            .filter(|log| log.first_offset() < log.next_offset())
            .map_or(self.next, Log::first_offset);
        on_disk.min(self.live.front().map(Record::from).unwrap_or(self.next))
    }

    /// Takes in `record` without the disk: it is readable at once, and is written off the Core
    /// lock (see [`Recorder`]). The caller asks [`Screen::has_room`] first.
    pub fn append_deferred(&mut self, record: SharedRecord) -> Result<()> {
        let disk = self.disk.as_mut().ok_or_else(closed_screen)?;
        if record.from() != self.next {
            return Err(errors::internal("Noncontiguous screen record"));
        }
        self.modes.observe(&record, &mut disk.log);
        if self.recording {
            disk.queue(record.clone());
        }
        self.next = record.end();
        self.keep_live(record);
        Ok(())
    }

    /// Whether the screen may take in what one more read of the supervisor brings. The output that
    /// is not on the disk yet is part of what memory holds, never more than it: past that, the
    /// supervisor keeps the output until the disk has caught up.
    pub fn has_room(&self) -> bool {
        let Some(first) = self.disk.as_ref().and_then(Recorder::first_unwritten) else {
            return true;
        };
        let written = self.live.partition_point(|record| record.end() <= first);
        let bytes: usize = self.live.range(written..).map(data_bytes).sum();
        bytes + limits::TERMINAL_PAYLOAD_BYTES <= limits::TAIL_BYTES
            && self.live.len() - written + RECORDS_OF_A_READ <= LIVE_RECORDS
    }

    /// What is written to the disk for this screen, for the writer (`terminal_writes`).
    pub fn recorder(&mut self) -> Option<&mut Recorder> {
        self.disk.as_mut()
    }

    /// Where the output ends that is written, when the supervisor was not told of all of it.
    pub fn written_unacknowledged(&self) -> Option<u64> {
        let through = self.disk.as_ref()?.written_through().unwrap_or(self.next);
        (through > self.acknowledged).then_some(through)
    }

    /// The output the supervisor was not told to drop and the disk has, with the flush it needs,
    /// once. Output that waits to be written is left for later; what was not recorded waits for
    /// nothing.
    pub fn take_durable(&mut self) -> Option<Durable> {
        let through = self.written_unacknowledged()?;
        let disk = self.disk.as_mut()?;
        let from = std::mem::replace(&mut self.acknowledged, through);
        Some(Durable {
            unsynced: disk.log.take_unsynced(),
            from,
            through,
        })
    }

    /// The flush of `durable` is done.
    pub fn note_flushed(&mut self, durable: &Durable) {
        self.flushed = self.flushed.max(durable.through);
    }

    /// Where the output ends that is on the disk to stay, or was never to be there.
    pub fn flushed_through(&self) -> u64 {
        self.flushed
    }

    /// Owes the acknowledgement of `durable` again, when the supervisor did not take it.
    pub fn owe_acknowledgement(&mut self, durable: &Durable) {
        self.acknowledged = self.acknowledged.min(durable.from);
    }

    /// Owes `durable` again, when its flush failed: the next one retries it.
    pub fn restore_durable(&mut self, durable: &Durable) {
        self.owe_acknowledgement(durable);
        if let (Some(unsynced), Some(disk)) = (&durable.unsynced, &mut self.disk) {
            disk.log.restore_unsynced(unsynced);
        }
    }

    /// Keeps `record` in memory, after what is there, and lets go of the oldest output past the
    /// bounds. Where nothing is recorded, memory is the whole tail, and a short data record joins
    /// the one before it: a terminal that reads in small pieces would otherwise run out of records
    /// long before it holds a tail. Where the disk records the output, the disk serves the tail and
    /// every record stays as it came, which is the unit an agent's output is decoded in. Output that
    /// waits to be written stays, whatever its size: only memory has it.
    fn keep_live(&mut self, record: LiveRecord) {
        let records = self.records();
        let merged = !records && recorder::joins(self.live.back_mut(), &record);
        if let LiveRecord::Data { bytes, .. } = &record {
            self.live_bytes += bytes.len();
        }
        if !merged {
            self.live.push_back(record);
        }
        let unwritten = self.disk.as_ref().and_then(Recorder::first_unwritten);
        while (self.live_bytes > limits::TAIL_BYTES || self.live.len() > LIVE_RECORDS)
            && let Some(oldest) = self
                .live
                .pop_front_if(|oldest| unwritten.is_none_or(|first| oldest.end() <= first))
        {
            self.live_bytes -= data_bytes(&oldest);
        }
    }

    fn log(&self) -> Option<&Log> {
        self.disk.as_ref().map(|disk| &disk.log)
    }

    /// [`Screen::append_deferred`] for `bytes` of any length, in records of the size a terminal frame
    /// holds.
    pub fn append_data_deferred(&mut self, offset: u64, bytes: Vec<u8>) -> Result<()> {
        if offset != self.next {
            return Err(errors::internal("Noncontiguous screen bytes"));
        }
        for chunk in bytes.chunks(limits::TERMINAL_PAYLOAD_BYTES) {
            self.append_deferred(LiveRecord::Data {
                offset: self.next,
                bytes: Arc::new(chunk.to_vec()),
            })?;
        }
        Ok(())
    }

    pub fn tail_start(&self) -> u64 {
        let desired = self
            .next
            .saturating_sub(limits::TAIL_BYTES as u64)
            .max(self.first_offset());
        let live_first = self.live.front().map(Record::from).unwrap_or(self.next);
        if desired < live_first {
            // The disk serves what memory no longer holds only when it reaches memory: with a
            // hole between them (recording was off), the tail starts at memory, where the
            // output is whole, and no gap is announced for bytes that are still held.
            match self.log() {
                Some(disk) if disk.next_offset() >= live_first => {
                    disk.align_forward(desired).min(live_first)
                }
                _ => live_first,
            }
        } else {
            self.live
                .iter()
                .find(|record| record.from() >= desired)
                .map(Record::from)
                .unwrap_or(self.next)
        }
    }

    /// The next slice of at most `maximum` bytes of a replay from `from` up to `to`. Output that
    /// is only on the disk is not read here, which would wait for the disk under the Core lock.
    pub fn replay_read(&self, from: u64, to: u64, maximum: usize) -> Result<ReplayRead> {
        let live_first = self.live.front().map(Record::from).unwrap_or(self.next);
        let on_disk = self.log().map_or(0, Log::next_offset);
        match self.log().filter(|_| from < live_first && from < on_disk) {
            Some(disk) => disk
                .reader(from, to.min(live_first).min(on_disk), maximum)
                .map(ReplayRead::Disk)
                .map_err(errors::storage),
            None => self.read(from, to, maximum).map(ReplayRead::Ready),
        }
    }

    pub fn read(&self, from: u64, to: u64, maximum: usize) -> Result<Vec<Record>> {
        if from < self.first_offset() || from > to || to > self.next {
            return Err(errors::internal("Screen cursor outside retained range"));
        }
        let mut result = Vec::new();
        let mut position = from;
        let mut remaining = maximum;
        let live_first = self.live.front().map(Record::from).unwrap_or(self.next);
        let on_disk = self.log().map_or(0, Log::next_offset);
        if let Some(disk) = self
            .log()
            .filter(|_| position < live_first && position < on_disk)
        {
            for record in disk.read(position, to.min(live_first).min(on_disk), remaining)? {
                if let Record::Data { bytes, .. } = &record {
                    remaining -= bytes.len();
                }
                position = record.end();
                result.push(record);
            }
        }
        if remaining == 0 || position == to {
            return Ok(result);
        }
        if position < live_first {
            // The disk reader returns a bounded batch. More persisted records
            // must be read on the next pump, not reported as missing output.
            if position < on_disk {
                return Ok(result);
            }
            let end = to.min(live_first);
            result.push(Record::Gap {
                from: position,
                to: end,
            });
            position = end;
        }
        for record in &self.live {
            if record.end() <= position || record.from() >= to {
                continue;
            }
            if remaining == 0 {
                break;
            }
            let record = match record {
                LiveRecord::Data { offset, bytes } => {
                    let start = position.saturating_sub(*offset) as usize;
                    let end = bytes
                        .len()
                        .min((to - offset) as usize)
                        .min(start + remaining);
                    remaining -= end - start;
                    Record::Data {
                        offset: offset + start as u64,
                        bytes: bytes[start..end].to_vec(),
                    }
                }
                LiveRecord::Gap { from, to: end } => Record::Gap {
                    from: position.max(*from),
                    to: to.min(*end),
                },
            };
            position = record.end();
            result.push(record);
        }
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use uuid::Uuid;

    #[test]
    fn disabled_recording_does_not_persist_terminal_bytes() {
        let path = std::env::temp_dir().join(format!("soyeht-next-screen-{}", Uuid::new_v4()));
        let mut screen = Screen::open(&path, true).unwrap();
        screen
            .append_flushed(Record::Data {
                offset: 0,
                bytes: b"saved".to_vec(),
            })
            .unwrap();
        screen.recording = false;
        screen
            .append_flushed(Record::Data {
                offset: 5,
                bytes: b"private".to_vec(),
            })
            .unwrap();
        assert_eq!(
            screen.read(5, 12, 64).unwrap(),
            vec![Record::Data {
                offset: 5,
                bytes: b"private".to_vec()
            }]
        );
        screen.recording = true;
        screen
            .append_flushed(Record::Data {
                offset: 12,
                bytes: b"again".to_vec(),
            })
            .unwrap();
        drop(screen);
        let screen = Screen::open(&path, true).unwrap();
        assert_eq!(
            screen.read(5, 17, 64).unwrap(),
            vec![
                Record::Gap { from: 5, to: 12 },
                Record::Data {
                    offset: 12,
                    bytes: b"again".to_vec()
                }
            ]
        );
        for file in fs::read_dir(&path).unwrap() {
            assert!(
                !fs::read(file.unwrap().path())
                    .unwrap()
                    .windows(7)
                    .any(|bytes| bytes == b"private")
            );
        }
        fs::remove_dir_all(path).unwrap();
    }

    #[test]
    fn a_released_screen_holds_no_output_and_takes_none() {
        let path = std::env::temp_dir().join(format!("soyeht-next-screen-{}", Uuid::new_v4()));
        let mut screen = Screen::open(&path, true).unwrap();
        screen.append_data_flushed(0, vec![b'x'; 1000]).unwrap();
        assert_eq!(screen.held_bytes(), 1000);

        screen.release();

        assert_eq!(screen.held_bytes(), 0);
        assert_eq!(screen.next_offset(), 1000);
        assert_eq!(screen.first_offset(), 1000);
        assert_eq!(screen.tail_start(), 1000);
        assert!(screen.read(1000, 1000, 64).unwrap().is_empty());
        assert!(screen.take_durable().is_none());
        assert!(screen.append_data_flushed(1000, vec![b'y']).is_err());
        // The segment files are the pane's record and stay.
        assert!(fs::read_dir(&path).unwrap().next().is_some());
        fs::remove_dir_all(path).unwrap();
    }

    #[test]
    fn the_screen_of_a_pane_that_was_closed_before_the_engine_started_is_empty() {
        let mut screen = Screen::closed();
        assert_eq!((screen.first_offset(), screen.next_offset()), (0, 0));
        assert_eq!(screen.held_bytes(), 0);
        assert!(screen.append_data_flushed(0, vec![b'x']).is_err());
    }

    #[test]
    fn append_data_splits_bytes_at_the_terminal_record_limit() {
        let path = std::env::temp_dir().join(format!("soyeht-next-screen-{}", Uuid::new_v4()));
        let mut screen = Screen::open(&path, true).unwrap();
        let bytes = vec![b'x'; limits::TERMINAL_PAYLOAD_BYTES + 17];
        screen.append_data_flushed(0, bytes.clone()).unwrap();
        let records = screen.read(0, bytes.len() as u64, bytes.len()).unwrap();
        assert_eq!(records.len(), 2);
        assert_eq!(
            records
                .into_iter()
                .flat_map(|record| match record {
                    Record::Data { bytes, .. } => bytes,
                    Record::Gap { .. } => Vec::new(),
                })
                .collect::<Vec<_>>(),
            bytes
        );
        fs::remove_dir_all(path).unwrap();
    }

    /// The bytes of `[from, to)` the screen replays, which must all be data.
    fn replayed(screen: &Screen, from: u64, to: u64) -> Vec<u8> {
        let mut bytes = Vec::new();
        let mut next = from;
        while next < to {
            let batch = screen
                .read(next, to, limits::TERMINAL_PAYLOAD_BYTES)
                .unwrap();
            assert!(!batch.is_empty(), "no progress at {next}");
            for record in batch {
                let Record::Data {
                    offset,
                    bytes: data,
                } = record
                else {
                    panic!("a gap at {next} for output the screen holds");
                };
                assert_eq!(offset, next);
                next += data.len() as u64;
                bytes.extend(data);
            }
        }
        bytes
    }

    /// The pattern the short writes carry, so a replay is checked byte for byte.
    fn pattern(offset: u64) -> u8 {
        (offset / 7 % 251) as u8
    }

    const SHORT_WRITE: usize = 128;

    /// Writes what waits, as the writer does off the lock.
    fn write_waiting(screen: &mut Screen) {
        let recorder = screen.recorder().unwrap();
        let append = recorder.prepare_write().unwrap();
        append.write().unwrap();
        recorder.finish_write(&append).unwrap();
        assert!(!recorder.has_waiting());
    }

    fn feed_short_writes(screen: &mut Screen, from: u64, to: u64) {
        let mut offset = from;
        while offset < to {
            let end = (offset + SHORT_WRITE as u64).min(to);
            screen
                .append_deferred(Record::Data {
                    offset,
                    bytes: Arc::new((offset..end).map(pattern).collect()),
                })
                .unwrap();
            if !screen.has_room() {
                write_waiting(screen);
            }
            offset = end;
        }
    }

    /// The tail the screen replays for output that ended at `many`: it starts within the contract's
    /// window (section 6 of contract 08), and is contiguous, with no gap, and byte for byte what was
    /// written. Returns where it starts.
    fn assert_whole_tail(screen: &Screen, many: u64) -> u64 {
        let start = screen.tail_start();
        assert!(
            many - start >= (limits::TAIL_BYTES - limits::TERMINAL_PAYLOAD_BYTES) as u64
                && many - start <= limits::TAIL_BYTES as u64,
            "the tail starts at {start} of {many}"
        );
        let expected: Vec<u8> = (start..many).map(pattern).collect();
        assert_eq!(replayed(screen, start, many), expected);
        start
    }

    /// A terminal that does not record to the disk keeps a tail in memory only. The pty hands its
    /// output over in short reads, and the tail must still be what the contract promises: the last
    /// `TAIL_BYTES`, to the record boundary after them (the window of contract 08 section 6), as one
    /// contiguous replay with no gap, while memory stays bounded.
    #[test]
    fn short_writes_without_recording_replay_the_tail_the_contract_promises() {
        let path = std::env::temp_dir().join(format!("soyeht-next-screen-{}", Uuid::new_v4()));
        let mut screen = Screen::open(&path, false).unwrap();
        let few = 64 * 1024;
        feed_short_writes(&mut screen, 0, few);
        // Less than a tail was written: all of it replays.
        assert_eq!(screen.tail_start(), 0);
        let expected: Vec<u8> = (0..few).map(pattern).collect();
        assert_eq!(replayed(&screen, 0, few), expected);

        let many = (limits::TAIL_BYTES * 3) as u64;
        feed_short_writes(&mut screen, few, many);
        assert_whole_tail(&screen, many);
        // Memory stays bounded by the tail, in bytes and in records.
        assert!(screen.held_bytes() <= limits::TAIL_BYTES);
        assert!(screen.live.len() <= LIVE_RECORDS);
        fs::remove_dir_all(path).unwrap();
    }

    /// The log of a terminal could not be written for a while: what memory held of the output is
    /// in the log once it can be.
    #[test]
    fn short_writes_while_the_log_cannot_be_written_are_recorded_when_it_can() {
        let path = std::env::temp_dir().join(format!("soyeht-next-screen-{}", Uuid::new_v4()));
        let mut screen = Screen::in_memory(&path, true);
        let many = (limits::TAIL_BYTES * 3) as u64;
        feed_short_writes(&mut screen, 0, many);
        assert_whole_tail(&screen, many);
        assert!(screen.held_bytes() <= limits::TAIL_BYTES && screen.live.len() <= LIVE_RECORDS);
        write_waiting(&mut screen);
        assert_whole_tail(&Screen::open(&path, true).unwrap(), many);
        fs::remove_dir_all(path).unwrap();
    }

    /// A recorded terminal keeps each record it is given, on the disk and in memory, and its replay
    /// reads the tail from the disk past what memory holds.
    #[test]
    fn short_writes_with_recording_keep_their_records() {
        let path = std::env::temp_dir().join(format!("soyeht-next-screen-{}", Uuid::new_v4()));
        let mut screen = Screen::open(&path, true).unwrap();
        let many = (limits::TAIL_BYTES * 3) as u64;
        feed_short_writes(&mut screen, 0, many);
        assert_whole_tail(&screen, many);
        // The memory of a screen that waits for the disk is no larger than of one that does not.
        assert!(screen.held_bytes() <= limits::TAIL_BYTES);
        write_waiting(&mut screen);
        // Memory keeps the records as they came too: they are the unit an agent's output decodes in.
        assert!(
            screen
                .live
                .iter()
                .all(|record| record.end() - record.from() == SHORT_WRITE as u64)
        );
        drop(screen);

        let screen = Screen::open(&path, true).unwrap();
        let records = screen.read(0, many, SHORT_WRITE * 4).unwrap();
        assert!(
            records
                .iter()
                .all(|record| record.end() - record.from() == SHORT_WRITE as u64)
        );
        fs::remove_dir_all(path).unwrap();
    }

    /// A hole the disk does not fill (recording was switched off) is not part of the tail: the tail
    /// starts where memory holds the output whole, and announces no gap for it.
    #[test]
    fn a_tail_never_starts_before_a_hole_the_disk_does_not_fill() {
        let path = std::env::temp_dir().join(format!("soyeht-next-screen-{}", Uuid::new_v4()));
        let mut screen = Screen::open(&path, true).unwrap();
        feed_short_writes(&mut screen, 0, 1024);
        screen.recording = false;
        let many = (limits::TAIL_BYTES * 3) as u64;
        feed_short_writes(&mut screen, 1024, many);
        assert!(assert_whole_tail(&screen, many) > 1024);
        fs::remove_dir_all(path).unwrap();
    }

    /// Recording switched off and on again, and output a capture shares with the screen: the bytes
    /// a replay reads are the bytes that were written, and what the capture holds does not change.
    #[test]
    fn switching_recording_and_sharing_bytes_do_not_change_what_a_replay_reads() {
        let path = std::env::temp_dir().join(format!("soyeht-next-screen-{}", Uuid::new_v4()));
        let mut screen = Screen::open(&path, true).unwrap();
        let third = limits::TAIL_BYTES as u64;
        feed_short_writes(&mut screen, 0, third);
        screen.recording = false;
        feed_short_writes(&mut screen, third, 2 * third);
        let shared = Arc::new(
            (2 * third..2 * third + 100)
                .map(pattern)
                .collect::<Vec<u8>>(),
        );
        screen
            .append_deferred(LiveRecord::Data {
                offset: 2 * third,
                bytes: Arc::clone(&shared),
            })
            .unwrap();
        feed_short_writes(&mut screen, 2 * third + 100, 2 * third + 200);
        screen.recording = true;
        let many = 3 * third;
        feed_short_writes(&mut screen, 2 * third + 200, many);
        assert_eq!(shared.len(), 100, "joining records changed a shared one");
        assert_whole_tail(&screen, many);
        fs::remove_dir_all(path).unwrap();
    }

    /// A record that is a gap is never joined to the data around it.
    #[test]
    fn a_gap_between_short_records_stays_a_gap() {
        let path = std::env::temp_dir().join(format!("soyeht-next-screen-{}", Uuid::new_v4()));
        let mut screen = Screen::open(&path, false).unwrap();
        feed_short_writes(&mut screen, 0, 300);
        screen
            .append_deferred(Record::Gap { from: 300, to: 500 })
            .unwrap();
        feed_short_writes(&mut screen, 500, 800);
        let records = screen.read(0, 800, limits::TERMINAL_PAYLOAD_BYTES).unwrap();
        let shape: Vec<(bool, u64, u64)> = records
            .iter()
            .map(|record| {
                (
                    matches!(record, Record::Gap { .. }),
                    record.from(),
                    record.end(),
                )
            })
            .collect();
        assert_eq!(
            shape,
            [(false, 0, 300), (true, 300, 500), (false, 500, 800)]
        );
        fs::remove_dir_all(path).unwrap();
    }

    #[test]
    fn replay_continues_after_a_bounded_disk_batch_without_inventing_a_gap() {
        let path = std::env::temp_dir().join(format!("soyeht-next-screen-{}", Uuid::new_v4()));
        let mut screen = Screen::open(&path, true).unwrap();
        for offset in 0..300 {
            screen
                .append_flushed(Record::Data {
                    offset,
                    bytes: vec![b'x'],
                })
                .unwrap();
        }
        drop(screen);

        let mut screen = Screen::open(&path, true).unwrap();
        screen
            .append_flushed(Record::Data {
                offset: 300,
                bytes: vec![b'y'],
            })
            .unwrap();

        let mut next = 0;
        let mut batches = 0;
        let mut replayed = Vec::new();
        while next < 301 {
            let batch = screen
                .read(next, 301, limits::TERMINAL_PAYLOAD_BYTES)
                .unwrap();
            assert!(!batch.is_empty());
            batches += 1;
            for record in batch {
                let Record::Data { offset, bytes } = record else {
                    panic!("persisted data must not replay as a gap");
                };
                assert_eq!(offset, next);
                next += bytes.len() as u64;
                replayed.extend(bytes);
            }
        }
        assert!(batches > 1);
        assert_eq!(replayed, [vec![b'x'; 300], vec![b'y']].concat());
        fs::remove_dir_all(path).unwrap();
    }
}
