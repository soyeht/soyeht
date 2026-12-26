//! The sizes a pane's output was written at (ADR 0224), a part of the [`Log`](super::Log) that holds
//! that output: a program draws for the size its terminal has, so what it wrote is laid out again at
//! the size it wrote for.
//!
//! The log writes one line for each size, `offset cols rows`, into the file `sizes` beside its
//! segments, in the write that has the first byte of that size, and drops the lines of a segment in
//! the write that removes the segment. So it has the three steps of that write: [`Sizes::prepare`]
//! and [`Sizes::commit`] touch only memory, and [`Change::write`] does the work on the file. Only
//! this module knows the file. Nothing it says is worth failing for: a file that is missing, empty or
//! not readable is history of no known size.

use soyeht_platform::{fs::OpenOptionsPrivateExt, log};
use soyeht_protocol::limits;
use std::cell::Cell;
use std::fs::OpenOptions;
use std::io::{self, ErrorKind, Read, Write};
use std::path::{Path, PathBuf};

const FILE: &str = "sizes";
/// The lines the file has before it is written anew with the sizes that are kept.
const MOST_LINES: usize = 4 * limits::TERMINAL_SIZES;
/// The longest line: an offset, two sizes, what is between them and the line feed.
const LINE_BYTES: usize = "18446744073709551615 65535 65535\n".len();

/// The output from `from` on was written for a terminal of `cols` by `rows`, up to the next one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Size {
    pub from: u64,
    pub cols: u16,
    pub rows: u16,
}

/// The newest sizes of a log's output, oldest first, at most `limits::TERMINAL_SIZES`. Output
/// before the first one was written at a size nobody noted.
#[derive(Default)]
pub(super) struct Sizes {
    /// The sizes the file says, of output the log holds.
    written: Vec<Size>,
    /// The sizes no write took along yet.
    waiting: Vec<Size>,
    file: PathBuf,
    /// The lines of the file, when the next one can be added to it. None when the file has to be
    /// written anew: it is not all lines, as after a write that was cut short.
    lines: Option<usize>,
    /// The file was read and has more than the lines of this output. The next write takes that out:
    /// what comes in the place of lost output is not of its sizes.
    stale: bool,
    /// The file refused a write. The sizes are kept in memory from there on.
    refused: bool,
}

impl Sizes {
    /// The sizes of the log of `directory`, whose output ends at `next`. A size past the end is of
    /// output that a power loss took.
    pub(super) fn open(directory: &Path, next: u64) -> Self {
        let file = directory.join(FILE);
        let mut written = Vec::new();
        let mut lines = Some(0);
        let mut stale = false;
        let text = match read(&file) {
            Ok(text) => text,
            Err(error) => {
                if error.kind() != ErrorKind::NotFound {
                    log::failure("store.terminal_sizes_not_read", &error);
                    lines = None;
                }
                String::new()
            }
        };
        for line in text.split_inclusive('\n') {
            match parse(line) {
                Some(size) if size.from < next => {
                    keep(&mut written, size);
                    lines = lines.map(|lines| lines + 1);
                }
                _ => {
                    lines = None;
                    stale = true;
                    break;
                }
            }
        }
        Self {
            written,
            waiting: Vec::new(),
            file,
            lines,
            stale,
            refused: false,
        }
    }

    /// Notes that the output from `size.from` on is written at this size. False when the sizes
    /// already said so.
    pub(super) fn note(&mut self, size: Size) -> bool {
        let before = self.all();
        keep(&mut self.waiting, size);
        self.all() != before
    }

    /// Whether output before `next` is of a size that is not written.
    pub(super) fn owes(&self, next: u64) -> bool {
        self.waiting.first().is_some_and(|size| size.from < next)
    }

    /// The sizes noted so far that no write has taken along yet.
    pub(super) fn waiting_sizes(&self) -> Vec<Size> {
        self.waiting.clone()
    }

    /// What a write changes that leaves the log with output from `first` up to `next`: the sizes of
    /// that output are written, and the ones of what is before it go. None when there is nothing
    /// to change.
    pub(super) fn prepare(&self, first: u64, next: u64) -> Option<Change> {
        let ended = |sizes: &[Size]| sizes.iter().skip(1).take_while(|s| s.from <= first).count();
        if !self.stale && !self.owes(next) && ended(&self.written) == 0 {
            return None;
        }
        let reached = self.waiting.iter().take_while(|size| size.from < next);
        let taken: Vec<Size> = reached.copied().collect();
        let mut sizes = self.written.clone();
        let mut added = taken.clone();
        added.retain(|size| keep(&mut sizes, *size));
        let ended = ended(&sizes);
        sizes.drain(..ended);
        let present = self
            .lines
            .filter(|lines| ended == 0 && lines + added.len() <= MOST_LINES);
        let lines = if present.is_some() { &added } else { &sizes };
        Some(Change {
            text: lines.iter().map(line).collect(),
            lines: present.unwrap_or(0) + lines.len(),
            anew: present.is_none(),
            file: self.file.clone(),
            refused: Cell::new(self.refused),
            taken,
            sizes,
        })
    }

    /// Takes in a change that was written. A size noted since then waits for the next write.
    pub(super) fn commit(&mut self, change: &Change) {
        self.waiting.retain(|size| !change.taken.contains(size));
        self.written.clone_from(&change.sizes);
        self.lines = Some(change.lines);
        self.stale = false;
        self.refused = change.refused.get();
    }

    /// The sizes of the output from `from` on, the one in force there first. The last can be of
    /// output still to come.
    pub(super) fn since(&self, from: u64) -> Vec<Size> {
        let mut sizes = self.all();
        let in_force = sizes.iter().rposition(|size| size.from <= from);
        sizes.drain(..in_force.unwrap_or(0));
        for size in &mut sizes {
            size.from = size.from.max(from);
        }
        sizes
    }

    fn all(&self) -> Vec<Size> {
        let mut all = self.written.clone();
        for size in &self.waiting {
            keep(&mut all, *size);
        }
        all
    }
}

/// What one write of the log changes in the file.
pub(super) struct Change {
    file: PathBuf,
    /// The lines to write, after the ones the file has or, `anew`, in their place.
    text: String,
    anew: bool,
    /// The lines the file has then.
    lines: usize,
    /// The sizes the file says then.
    sizes: Vec<Size>,
    /// The ones of them that waited.
    taken: Vec<Size>,
    /// The file refused this write or one before it.
    refused: Cell<bool>,
}

impl Change {
    /// Writes the lines. As a record of a terminal's output they are not flushed here: after a power
    /// loss a line can be missing, and its output is then taken to have the size before it (ADR
    /// 0224). A file that refuses them fails nothing.
    pub(super) fn write(&self) {
        if self.refused.get() || (self.text.is_empty() && !self.anew) {
            return;
        }
        let written = OpenOptions::new()
            .write(true)
            .create(true)
            .append(!self.anew)
            .truncate(self.anew)
            .owner_only()
            .open_no_follow(&self.file)
            .and_then(|mut file| file.write_all(self.text.as_bytes()));
        if let Err(error) = written {
            self.refused.set(true);
            log::failure("store.terminal_sizes_not_written", &error);
        }
    }
}

fn line(size: &Size) -> String {
    format!("{} {} {}\n", size.from, size.cols, size.rows)
}

/// Adds `size` to `sizes`, in place of the ones from its offset on: a size nothing was written at
/// is no size of the output. False when nothing changed.
fn keep(sizes: &mut Vec<Size>, size: Size) -> bool {
    let before = sizes.len();
    sizes.retain(|kept| kept.from < size.from);
    let replaced = sizes.len() < before;
    let same = |kept: &Size| (kept.cols, kept.rows) == (size.cols, size.rows);
    if sizes.last().is_some_and(same) {
        return replaced;
    }
    sizes.push(size);
    if sizes.len() > limits::TERMINAL_SIZES {
        // The oldest output kept a size for is drawn at the oldest size kept.
        let oldest = sizes.remove(0);
        if let Some(next) = sizes.first_mut() {
            next.from = oldest.from;
        }
    }
    true
}

/// The text of `file`. A file that is longer than any this module writes is not read.
fn read(file: &Path) -> io::Result<String> {
    let most = MOST_LINES * LINE_BYTES;
    let mut text = String::new();
    OpenOptions::new()
        .read(true)
        .open_no_follow(file)?
        .take(most as u64 + 1)
        .read_to_string(&mut text)?;
    if text.len() > most {
        return Err(ErrorKind::FileTooLarge.into());
    }
    Ok(text)
}

/// The size a whole line holds. A line cut short holds none, and neither does one that says a size
/// no terminal is given.
fn parse(line: &str) -> Option<Size> {
    let fields: Vec<&str> = line.strip_suffix('\n')?.split(' ').collect();
    let [from, cols, rows] = fields[..] else {
        return None;
    };
    let (Ok(from), Ok(cols), Ok(rows)) = (from.parse(), cols.parse(), rows.parse()) else {
        return None;
    };
    let given = |cells: u16| (1..=limits::PANE_MAX_CELLS).contains(&usize::from(cells));
    (given(cols) && given(rows)).then_some(Size { from, cols, rows })
}

#[cfg(test)]
mod tests;
