//! The sizes a pane's output was written at (ADR 0224), a part of the [`Log`](super::Log) that holds
//! that output: a program draws for the size its terminal has, so what it wrote is laid out again at
//! the size it wrote for.
//!
//! The log writes one line for each size, `offset cols rows`, into the file `sizes` beside its
//! segments, in the step that writes the first byte of that size, and drops the lines of a segment
//! in the step that drops the segment. Only this module knows the file. Nothing it says is worth
//! failing for: a file that is missing, empty or not readable is history of no known size.

use soyeht_platform::{fs::OpenOptionsPrivateExt, log};
use soyeht_protocol::limits;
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
    /// The sizes the log holds output of. They are in the file.
    written: Vec<Size>,
    /// The sizes no output of the log was written at yet.
    waiting: Vec<Size>,
    file: PathBuf,
    /// The lines of the file, when the next one can be added to it. None when the file has to be
    /// written anew: it is not all lines, as after a write that was cut short.
    lines: Option<usize>,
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
                    break;
                }
            }
        }
        Self {
            written,
            waiting: Vec::new(),
            file,
            lines,
            refused: false,
        }
    }

    /// Notes that the output from `size.from` on is written at this size, in a log that ends at
    /// `next`. False when the sizes already said so.
    pub(super) fn note(&mut self, size: Size, next: u64) -> bool {
        let before = self.all();
        keep(&mut self.waiting, size);
        let changed = self.all() != before;
        self.reached(next);
        changed
    }

    /// The log holds output up to `next`: the sizes of that output are written.
    pub(super) fn reached(&mut self, next: u64) {
        while self.waiting.first().is_some_and(|size| size.from < next) {
            let size = self.waiting.remove(0);
            if keep(&mut self.written, size) {
                match self.lines {
                    Some(lines) if lines < MOST_LINES => self.write(&[size], Some(lines)),
                    _ => self.write(&self.written.clone(), None),
                }
            }
        }
    }

    /// The log holds nothing before `first` any more: neither do the sizes.
    pub(super) fn trim(&mut self, first: u64) {
        let ended = self.written.iter().skip(1).take_while(|s| s.from <= first);
        let ended = ended.count();
        self.written.drain(..ended);
        if self.lines.is_some_and(|lines| lines > self.written.len()) {
            self.write(&self.written.clone(), None);
        }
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

    /// Writes the lines of `sizes`: after the `present` ones, or as the whole file. As a record of
    /// a terminal's output it is not flushed here, which would wait for the disk: after a power loss
    /// a line can be missing, and its output is then taken to have the size before it (ADR 0224).
    fn write(&mut self, sizes: &[Size], present: Option<usize>) {
        if self.refused {
            return;
        }
        let text: String = sizes
            .iter()
            .map(|size| format!("{} {} {}\n", size.from, size.cols, size.rows))
            .collect();
        let written = OpenOptions::new()
            .write(true)
            .create(true)
            .append(present.is_some())
            .truncate(present.is_none())
            .owner_only()
            .open_no_follow(&self.file)
            .and_then(|mut file| file.write_all(text.as_bytes()));
        match written {
            Ok(()) => self.lines = Some(present.unwrap_or(0) + sizes.len()),
            Err(error) => {
                self.refused = true;
                log::failure("store.terminal_sizes_not_written", &error);
            }
        }
    }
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
