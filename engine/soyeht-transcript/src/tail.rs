//! Reading the new lines of one record, a bounded step at a time.

use crate::draft::{Decoder, Draft};
use serde_json::Value;
use soyeht_protocol::limits::{RENDERED_VIEW_LINE_BYTES, RENDERED_VIEW_READ_BYTES};
use std::{
    fs::File,
    io::{self, Read, Seek, SeekFrom},
    path::PathBuf,
};

/// How many of the last bytes read are kept and compared at their place before reading on, so a
/// record replaced with one as long or longer is known to be another one.
const TAIL_MARK_BYTES: usize = 64;

/// What one step of a [`Tail`] found.
#[derive(Debug, Default)]
pub struct Step {
    pub drafts: Vec<Draft>,
    /// The lines the step could not use: not JSON, too long, or a kind the decoder does not know.
    pub ignored: u32,
    /// The record was replaced or rewritten: the step started again from the newest bytes and what
    /// came before is no longer true.
    pub reset: bool,
    /// The record has history before the first line this step read.
    pub earlier: bool,
    /// The step stopped at its byte limit and the record has more: step again.
    pub more: bool,
}

/// One record being followed. It owns the decoder, which keeps what it needs between lines, so it
/// moves as a whole to the thread that steps it and comes back (the Core lock is never held across
/// the read).
pub struct Tail {
    path: PathBuf,
    make: fn() -> Box<dyn Decoder>,
    decoder: Box<dyn Decoder>,
    started: bool,
    /// The offset of the first byte not read yet.
    offset: u64,
    /// The offset of the first byte of the line in `pending`.
    line_start: u64,
    /// The start of a line not finished yet.
    pending: Vec<u8>,
    /// The last bytes read ending at `offset`, to tell when the record was replaced in place.
    mark: Vec<u8>,
    /// Drop bytes up to the next newline: the line began before the bytes this tail read, or it is
    /// too long.
    skipping: bool,
}

impl Tail {
    pub fn new(path: PathBuf, make: fn() -> Box<dyn Decoder>) -> Self {
        Self {
            path,
            make,
            decoder: make(),
            started: false,
            offset: 0,
            line_start: 0,
            pending: Vec::new(),
            mark: Vec::new(),
            skipping: false,
        }
    }

    /// Reads what was written since the last step, at most [`RENDERED_VIEW_READ_BYTES`]. The first
    /// step reads the newest bytes of the record, not its start: a record can be hundreds of
    /// megabytes. A record that cannot be opened is the caller's to report.
    pub fn poll(&mut self) -> io::Result<Step> {
        let mut file = File::open(&self.path)?;
        let len = file.metadata()?.len();
        let window = RENDERED_VIEW_READ_BYTES as u64;
        let mut step = Step::default();
        let replaced = self.started && len >= self.offset && !self.matches(&mut file)?;
        if !self.started || len < self.offset || replaced {
            step.reset = self.started;
            self.started = true;
            self.decoder = (self.make)();
            self.pending.clear();
            self.mark.clear();
            self.offset = len.saturating_sub(window);
            self.line_start = self.offset;
            self.skipping = self.offset > 0;
            step.earlier = self.offset > 0;
            file.seek(SeekFrom::Start(self.offset))?;
        } else if self.mark.is_empty() {
            file.seek(SeekFrom::Start(self.offset))?;
        }
        let mut chunk = Vec::new();
        file.take(window).read_to_end(&mut chunk)?;
        self.remember(&chunk);
        self.consume(&chunk, &mut step);
        self.offset += chunk.len() as u64;
        step.more = self.offset < len;
        Ok(step)
    }

    /// Whether the bytes at the end of what was read before are still there, leaving `file` at
    /// `self.offset` when they are.
    fn matches(&self, file: &mut File) -> io::Result<bool> {
        if self.mark.is_empty() {
            return Ok(true);
        }
        file.seek(SeekFrom::Start(self.offset - self.mark.len() as u64))?;
        let mut seen = [0u8; TAIL_MARK_BYTES];
        let seen = &mut seen[..self.mark.len()];
        match file.read_exact(seen) {
            Ok(()) => Ok(seen == self.mark.as_slice()),
            Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => Ok(false),
            Err(error) => Err(error),
        }
    }

    fn remember(&mut self, chunk: &[u8]) {
        if chunk.len() >= TAIL_MARK_BYTES {
            self.mark.clear();
            self.mark
                .extend_from_slice(&chunk[chunk.len() - TAIL_MARK_BYTES..]);
        } else if !chunk.is_empty() {
            let keep = TAIL_MARK_BYTES.saturating_sub(chunk.len());
            if self.mark.len() > keep {
                self.mark.drain(..self.mark.len() - keep);
            }
            self.mark.extend_from_slice(chunk);
        }
    }

    fn consume(&mut self, chunk: &[u8], step: &mut Step) {
        let mut pos = self.offset;
        let mut rest = chunk;
        while let Some(end) = rest.iter().position(|byte| *byte == b'\n') {
            let (line, after) = rest.split_at(end);
            self.extend(line, step);
            if self.skipping {
                self.skipping = false;
            } else {
                self.finish(step);
            }
            pos += (end + 1) as u64;
            self.line_start = pos;
            self.pending.clear();
            rest = &after[1..];
        }
        self.extend(rest, step);
    }

    /// Adds bytes of the line being read, unless it is too long to be one.
    fn extend(&mut self, bytes: &[u8], step: &mut Step) {
        if self.skipping {
            return;
        }
        if self.pending.len() + bytes.len() > RENDERED_VIEW_LINE_BYTES {
            self.pending.clear();
            self.skipping = true;
            step.ignored += 1;
            return;
        }
        self.pending.extend_from_slice(bytes);
    }

    fn finish(&mut self, step: &mut Step) {
        if self.pending.iter().all(u8::is_ascii_whitespace) {
            return;
        }
        let Ok(record) = serde_json::from_slice::<Value>(&self.pending) else {
            step.ignored += 1;
            return;
        };
        if !self
            .decoder
            .record(self.line_start, &record, &mut step.drafts)
        {
            step.ignored += 1;
        }
    }
}

/// Where the steps of a view come from: a line file the harness appends to ([`Tail`]), or a
/// conversation the harness keeps in a server, read through a command ([`Listing`]). Both give the
/// same [`Step`] of [`Draft`]s, so the view and the engine do not tell them apart. A step may run a
/// command or read a file, so it runs off the Core lock.
///
/// [`Listing`]: crate::Listing
pub trait Source: Send {
    fn poll(&mut self) -> io::Result<Step>;
}

impl Source for Tail {
    fn poll(&mut self) -> io::Result<Step> {
        Tail::poll(self)
    }
}
