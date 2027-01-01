//! What a pane's screen puts on the disk: the pane's log, and the output taken in that is not in it
//! yet (ADR 0095).
//!
//! The output is queued here under the Core lock, which waits for nothing, and
//! `terminal_writes` writes it off the lock, in the order it came. The bytes are shared with the
//! memory of the screen, which keeps them until they are written.

use super::LiveRecord;
use crate::errors::{self, Result};
use soyeht_store::segments::{Append, Log, Record};
use std::collections::VecDeque;

pub struct Recorder {
    pub(super) log: Log,
    /// The output that is not in the log yet, from the end of the log on and with no hole.
    waiting: VecDeque<LiveRecord>,
}

impl Recorder {
    pub(super) fn new(log: Log) -> Self {
        Self {
            log,
            waiting: VecDeque::new(),
        }
    }

    /// Queues a record to be written. Output the screen took in without recording it, between the
    /// last record and this one, is recorded as a gap.
    pub(super) fn queue(&mut self, record: LiveRecord) {
        let end = self
            .waiting
            .back()
            .map_or(self.log.next_offset(), Record::end);
        if end < record.from() {
            self.waiting.push_back(Record::Gap {
                from: end,
                to: record.from(),
            });
        }
        self.waiting.push_back(record);
    }

    /// Whether there is a write to make: of output, or of the size of output that is written.
    pub fn has_waiting(&self) -> bool {
        !self.waiting.is_empty() || self.log.owes_size()
    }

    /// Where the output starts that only memory holds. A gap has nothing to hold.
    pub(super) fn first_unwritten(&self) -> Option<u64> {
        self.waiting.iter().find_map(|record| match record {
            Record::Data { offset, .. } => Some(*offset),
            Record::Gap { .. } => None,
        })
    }

    /// Where the first record that waits starts, if one does: all before it is written, or was
    /// never to be.
    pub(super) fn written_through(&self) -> Option<u64> {
        self.waiting.front().map(Record::from)
    }

    /// The write of all that waits, to be made off the lock. One at a time.
    pub fn prepare_write(&mut self) -> Result<Append> {
        self.let_go_of_written();
        let records = self.waiting.iter().cloned().collect();
        self.log.prepare(records).map_err(errors::storage)
    }

    /// Takes in a write that succeeded: what it wrote does not wait any more. A write that failed
    /// is not told here, and its output waits for the next one.
    pub fn finish_write(&mut self, append: &Append) -> Result<()> {
        self.log.commit(append)?;
        self.let_go_of_written();
        Ok(())
    }

    /// Lets go of what the log has. A log that could not be read whole at start may come back from
    /// a write with more than what was written, up to the middle of a record that waits.
    fn let_go_of_written(&mut self) {
        let written = self.log.next_offset();
        while let Some(record) = self.waiting.pop_front() {
            if let Some(left) = record.after(written) {
                self.waiting.push_front(left);
                break;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn a_log_that_comes_back_longer_takes_what_was_queued_meanwhile() {
        let folder = std::env::temp_dir().join(format!("soyeht-next-log-{}", uuid::Uuid::new_v4()));
        let output = |offset, text: &[u8]| LiveRecord::Data {
            offset,
            bytes: Arc::new(text.to_vec()),
        };
        let write = |recorder: &mut Recorder| {
            let append = recorder.prepare_write().unwrap();
            append.write().unwrap();
            append
        };
        let mut before = Recorder::new(Log::open(&folder).unwrap());
        before.queue(output(0, b"0123456789"));
        let append = write(&mut before);
        before.finish_write(&append).unwrap();

        let mut recorder = Recorder::new(Log::unwritable(&folder));
        recorder.queue(output(0, b"0123"));
        let append = write(&mut recorder);
        recorder.queue(output(4, b"456789ab"));
        recorder.finish_write(&append).unwrap();
        assert_eq!(recorder.first_unwritten(), Some(10));
        recorder.queue(output(12, b"cd"));
        let append = write(&mut recorder);
        recorder.finish_write(&append).unwrap();

        assert!(!recorder.has_waiting());
        let log = Log::open(&folder).unwrap();
        let read = log.read(0, log.next_offset(), 64).unwrap();
        let bytes = |record: Record| match record {
            Record::Data { bytes, .. } => bytes,
            Record::Gap { .. } => Vec::new(),
        };
        let all: Vec<u8> = read.into_iter().flat_map(bytes).collect();
        assert_eq!(all, b"0123456789abcd");
        std::fs::remove_dir_all(folder).unwrap();
    }
}
