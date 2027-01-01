//! What a pane's screen puts on the disk: the pane's log, and the output taken in that is not in it
//! yet (ADR 0095).
//!
//! The output is queued here under the Core lock, which waits for nothing, and
//! `terminal_writes` writes it off the lock, in the order it came. The bytes are shared with the
//! memory of the screen, which keeps them until they are written.

use super::{LIVE_RECORDS, LiveRecord, MERGED_RECORD_BYTES, data_bytes};
use crate::errors::{self, Result};
use soyeht_protocol::limits;
use soyeht_store::segments::{Append, Log, Record};
use std::{collections::VecDeque, sync::Arc};

/// Adds a short `record` to the data record before it. False when it has to be one of its own.
pub(super) fn joins(last: Option<&mut LiveRecord>, record: &LiveRecord) -> bool {
    match (record, last) {
        (LiveRecord::Data { bytes, .. }, Some(LiveRecord::Data { bytes: last, .. }))
            if last.len() + bytes.len() <= MERGED_RECORD_BYTES =>
        {
            let last = Arc::make_mut(last);
            last.reserve_exact(bytes.len());
            last.extend_from_slice(bytes);
            true
        }
        _ => false,
    }
}

pub struct Recorder {
    pub(super) log: Log,
    /// The output that is not in the log yet, from the end of the log on and with no hole.
    waiting: VecDeque<LiveRecord>,
    waiting_bytes: usize,
}

impl Recorder {
    pub(super) fn new(log: Log) -> Self {
        Self {
            log,
            waiting: VecDeque::new(),
            waiting_bytes: 0,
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
        self.waiting_bytes += data_bytes(&record);
        if self.log.is_writable() {
            self.waiting.push_back(record);
            return;
        }
        if !joins(self.waiting.back_mut(), &record) {
            self.waiting.push_back(record);
        }
        self.trim();
    }

    /// Drops the oldest queued records past the tail bounds while the log is not writable, keeping
    /// a single leading gap from the log's end so the next reopen still starts there.
    fn trim(&mut self) {
        let mut dropped = None;
        while self.waiting_bytes > limits::TAIL_BYTES
            || self.waiting.len() + usize::from(dropped.is_some()) > LIVE_RECORDS
        {
            let Some(oldest) = self.waiting.pop_front() else {
                break;
            };
            self.waiting_bytes -= data_bytes(&oldest);
            dropped = Some(oldest.end());
        }
        if let Some(mut to) = dropped {
            while let Some(gap) = self
                .waiting
                .pop_front_if(|record| matches!(record, Record::Gap { .. }))
            {
                to = gap.end();
            }
            let from = self.log.next_offset();
            if from < to {
                self.waiting.push_front(Record::Gap { from, to });
            }
        }
    }

    /// Whether there is a write to make: of output, or of the size of output that is written.
    pub fn has_waiting(&self) -> bool {
        !self.waiting.is_empty() || self.log.owes_size()
    }

    /// Where the output starts that only memory holds. A gap has nothing to hold.
    pub(super) fn first_unwritten(&self) -> Option<u64> {
        if !self.log.is_writable() {
            return None;
        }
        self.waiting.iter().find_map(|record| match record {
            Record::Data { offset, .. } => Some(*offset),
            Record::Gap { .. } => None,
        })
    }

    /// Where the first record that waits starts, if one does: all before it is written, or was
    /// never to be.
    pub(super) fn written_through(&self) -> Option<u64> {
        if !self.log.is_writable() {
            return None;
        }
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
            self.waiting_bytes -= data_bytes(&record);
            if let Some(left) = record.after(written) {
                self.waiting_bytes += data_bytes(&left);
                self.waiting.push_front(left);
                break;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
