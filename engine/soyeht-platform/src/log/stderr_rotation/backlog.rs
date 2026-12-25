//! The log lines between a program's standard error and its file.
//!
//! One thread reads the pipe ([`Backlog::fill`]) and another writes the file ([`Backlog::drain`]).
//! The reader waits only for the pipe, never for the disk, so the pipe does not stay full and
//! nobody who writes to standard error waits for the log: not a thread that holds the engine's Core
//! lock, not a panic, not a program this one started. When the disk is slower than the log, lines are
//! lost and counted.

use crate::log::{
    self,
    rotating::{LINE_MAX_BYTES, RotatingFile},
};
use std::{
    io::{self, Read},
    mem,
    sync::{Condvar, Mutex, MutexGuard, PoisonError},
};

const READ_CHUNK_BYTES: usize = 16 * 1024;
/// The most bytes of lines that wait for the disk, beside as many that are being written.
pub(super) const BACKLOG_BYTES: usize = 1024 * 1024;
/// A line the program writes into its own pipe on shutdown. Everything written before it has
/// been copied into the file by the time it is acknowledged. A writer that stopped in
/// the middle of a line leaves the marker glued to its end, so the marker is recognised at the
/// end of a line too.
pub(super) const FLUSH_MARKER: &[u8] = b"\0soyeht-log-flush\0\n";

#[derive(Default)]
struct Waiting {
    /// Whole lines, at most [`BACKLOG_BYTES`].
    lines: Vec<u8>,
    /// Lines that came after `lines` and found no room. Once one is lost so are the next, until
    /// the writer takes what waits: a loss is one gap, at the end of `lines`.
    lost: u64,
    /// Flush markers read. A marker is never lost.
    markers: usize,
    /// The pipe ended.
    ended: bool,
}

impl Waiting {
    fn is_empty(&self) -> bool {
        self.lines.is_empty() && self.lost == 0 && self.markers == 0
    }
}

#[derive(Default)]
pub(super) struct Backlog {
    waiting: Mutex<Waiting>,
    changed: Condvar,
}

impl Backlog {
    /// Reads the lines of `source` until it ends. A line longer than `LINE_MAX_BYTES` is cut and
    /// terminated; a final line without a newline gets one.
    pub(super) fn fill(&self, source: impl Read) -> io::Result<()> {
        let result = self.read(source);
        self.lock().ended = true;
        self.changed.notify_one();
        result
    }

    fn read(&self, mut source: impl Read) -> io::Result<()> {
        let mut chunk = vec![0_u8; READ_CHUNK_BYTES];
        let mut pending: Vec<u8> = Vec::new();
        loop {
            let count = match source.read(&mut chunk) {
                Ok(0) => break,
                Ok(count) => count,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error) => return Err(error),
            };
            pending.extend_from_slice(&chunk[..count]);
            if let Some(end) = pending.iter().rposition(|byte| *byte == b'\n') {
                let rest = pending.split_off(end + 1);
                self.push(&pending);
                pending = rest;
            }
            if pending.len() > LINE_MAX_BYTES {
                pending.push(b'\n');
                self.push(&pending);
                pending.clear();
            }
        }
        if !pending.is_empty() {
            pending.push(b'\n');
            self.push(&pending);
        }
        Ok(())
    }

    /// Adds whole lines, and counts the ones there is no room for.
    fn push(&self, lines: &[u8]) {
        let (lines, markers) = without_markers(lines);
        let mut waiting = self.lock();
        for line in lines.split_inclusive(|byte| *byte == b'\n') {
            if waiting.lost == 0 && waiting.lines.len() + line.len() <= BACKLOG_BYTES {
                waiting.lines.extend_from_slice(line);
            } else {
                waiting.lost += 1;
            }
        }
        waiting.markers += markers;
        drop(waiting);
        self.changed.notify_one();
    }

    /// Writes the lines into `log` until the pipe ends. Where lines were lost, a line says how
    /// many. `flushed` is called once per [`FLUSH_MARKER`], after every line before it is in
    /// `log` or lost; the marker itself is not logged.
    ///
    /// Once `log` refuses a line, that one and the rest of what was taken are lost, and `log` is
    /// opened again for what comes next: a disk that was full gets its log back when it has room.
    pub(super) fn drain(&self, log: &mut RotatingFile, mut flushed: impl FnMut()) {
        let mut refused = 0;
        while let Some(taken) = self.take() {
            if refused > 0 && log.reopen().and_then(|()| say_lost(log, refused)).is_ok() {
                refused = 0;
            }
            for line in taken.lines.split_inclusive(|byte| *byte == b'\n') {
                if refused > 0 || log.write_lines(line).is_err() {
                    refused += 1;
                }
            }
            if taken.lost > 0 && (refused > 0 || say_lost(log, taken.lost).is_err()) {
                refused += taken.lost;
            }
            for _ in 0..taken.markers {
                flushed();
            }
        }
    }

    /// Waits for lines and takes all of them, so the file is written with the lock released.
    /// `None` when the pipe ended and nothing is left.
    fn take(&self) -> Option<Waiting> {
        let mut waiting = self
            .changed
            .wait_while(self.lock(), |waiting| waiting.is_empty() && !waiting.ended)
            .unwrap_or_else(PoisonError::into_inner);
        let ended = waiting.ended;
        let next = Waiting {
            ended,
            ..Waiting::default()
        };
        let taken = mem::replace(&mut *waiting, next);
        (!taken.is_empty()).then_some(taken)
    }

    fn lock(&self) -> MutexGuard<'_, Waiting> {
        self.waiting.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

fn say_lost(log: &mut RotatingFile, count: u64) -> io::Result<()> {
    let line = log::record("log.lines_lost", &[("count", &count.to_string())]);
    log.write_lines(format!("{line}\n").as_bytes())
}

/// `lines` without the flush markers, and how many there were. Bytes in front of a marker are
/// a partial line: they stay, ended with a newline, so the next record starts on its own line.
fn without_markers(lines: &[u8]) -> (Vec<u8>, usize) {
    let mut kept = Vec::with_capacity(lines.len());
    let mut markers = 0;
    for line in lines.split_inclusive(|byte| *byte == b'\n') {
        let Some(partial) = line.strip_suffix(FLUSH_MARKER) else {
            kept.extend_from_slice(line);
            continue;
        };
        markers += 1;
        if !partial.is_empty() {
            kept.extend_from_slice(partial);
            kept.push(b'\n');
        }
    }
    (kept, markers)
}
