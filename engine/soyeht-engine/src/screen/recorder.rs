//! What a pane's screen puts on the disk: the pane's log, and the output taken in that is not in it
//! yet (ADR 0095).
//!
//! A terminal's output is queued here under the Core lock, which waits for nothing, and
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

    /// Writes a record and flushes it before it returns. A log has one writer: output that waits
    /// for the other one refuses this.
    pub(super) fn append_flushed(&mut self, record: LiveRecord) -> Result<()> {
        if !self.waiting.is_empty() {
            return Err(errors::internal("Output of the screen waits to be written"));
        }
        let from = self.log.next_offset();
        if from < record.from() {
            let to = record.from();
            self.log.append(LiveRecord::Gap { from, to })?;
        }
        Ok(self.log.append(record)?)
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
        let records = self.waiting.iter().cloned().collect();
        self.log.prepare(records).map_err(errors::storage)
    }

    /// Takes in a write that succeeded: what it wrote does not wait any more. A write that failed
    /// is not told here, and its output waits for the next one.
    pub fn finish_write(&mut self, append: &Append) -> Result<()> {
        self.log.commit(append)?;
        let written = self.log.next_offset();
        while self
            .waiting
            .front()
            .is_some_and(|record| record.end() <= written)
        {
            self.waiting.pop_front();
        }
        Ok(())
    }
}
