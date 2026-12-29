//! The sizes and terminal modes a pane's output was written with (ADR 0224), kept as part of the
//! [`Log`](super::Log) that holds that output.
//!
//! For each tracked kind, the log writes one line per change into its own file beside the segments
//! in the write that has the first byte of that change, and drops lines of a segment in the write
//! that removes the segment. So it has the three steps of that write: [`Notes::prepare`] and
//! [`Notes::commit`] touch only memory, and [`Change::write`] does the work on the file. Only this
//! module knows the files. Nothing it says is worth failing for: a file that is missing, empty or
//! not readable leaves history with no entries.

use soyeht_platform::{fs::OpenOptionsPrivateExt, log};
use soyeht_protocol::limits;
use std::cell::Cell;
use std::fs::OpenOptions;
use std::io::{self, ErrorKind, Read, Write};
use std::path::{Path, PathBuf};

/// The most mode changes kept for one pane.
const MOST_MODES: usize = 64;

#[cfg(test)]
const FILE: &str = Size::FILE;
#[cfg(test)]
const MOST_LINES: usize = 4 * Size::MOST;
#[cfg(test)]
const LINE_BYTES: usize = Size::LINE_BYTES;

/// The output from `from` on was written for a terminal of `cols` by `rows`, up to the next one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Size {
    pub from: u64,
    pub cols: u16,
    pub rows: u16,
}

/// The terminal modes in force from `from` on, one bit each, up to the next one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Modes {
    pub from: u64,
    pub set: u16,
}

pub(super) trait Note: Copy + PartialEq {
    const FILE: &'static str;
    /// The most entries kept in memory and rewritten to disk.
    const MOST: usize;
    /// The longest line written to the file, including the trailing line feed.
    const LINE_BYTES: usize;
    const NOT_READ: &'static str;
    const NOT_WRITTEN: &'static str;

    /// The offset the entry is in force from.
    fn at(&mut self) -> &mut u64;
    fn format_line(&self) -> String;
    fn parse_line(line: &str) -> Option<Self>;

    fn from(mut self) -> u64 {
        *self.at()
    }

    fn with_from(mut self, from: u64) -> Self {
        *self.at() = from;
        self
    }
}

/// The numbers of a line of `N`, with one space between two of them.
fn numbers<const N: usize>(line: &str) -> Option<[u64; N]> {
    let mut fields = line.strip_suffix('\n')?.split(' ');
    let mut numbers = [0; N];
    for number in &mut numbers {
        let Ok(parsed) = fields.next()?.parse() else {
            return None;
        };
        *number = parsed;
    }
    fields.next().is_none().then_some(numbers)
}

impl Note for Size {
    const FILE: &'static str = "sizes";
    const MOST: usize = limits::TERMINAL_SIZES;
    const LINE_BYTES: usize = "18446744073709551615 65535 65535\n".len();
    const NOT_READ: &'static str = "store.terminal_sizes_not_read";
    const NOT_WRITTEN: &'static str = "store.terminal_sizes_not_written";

    fn at(&mut self) -> &mut u64 {
        &mut self.from
    }

    fn format_line(&self) -> String {
        format!("{} {} {}\n", self.from, self.cols, self.rows)
    }

    fn parse_line(line: &str) -> Option<Self> {
        let [from, cols, rows] = numbers(line)?;
        let (Ok(cols), Ok(rows)) = (u16::try_from(cols), u16::try_from(rows)) else {
            return None;
        };
        let given = |cells: u16| (1..=limits::PANE_MAX_CELLS).contains(&usize::from(cells));
        (given(cols) && given(rows)).then_some(Size { from, cols, rows })
    }
}

impl Note for Modes {
    const FILE: &'static str = "modes";
    const MOST: usize = MOST_MODES;
    const LINE_BYTES: usize = "18446744073709551615 65535\n".len();
    const NOT_READ: &'static str = "store.terminal_modes_not_read";
    const NOT_WRITTEN: &'static str = "store.terminal_modes_not_written";

    fn at(&mut self) -> &mut u64 {
        &mut self.from
    }

    fn format_line(&self) -> String {
        format!("{} {}\n", self.from, self.set)
    }

    fn parse_line(line: &str) -> Option<Self> {
        let [from, set] = numbers(line)?;
        let Ok(set) = u16::try_from(set) else {
            return None;
        };
        Some(Modes { from, set })
    }
}

/// The newest notes of a log's output, oldest first, at most `T::MOST`. Output before the first
/// one has none noted.
pub(super) struct Notes<T: Note> {
    /// The entries the file says, of output the log holds.
    written: Vec<T>,
    /// The entries no write took along yet.
    waiting: Vec<T>,
    file: PathBuf,
    /// The lines of the file, when the next one can be added to it. None when the file has to be
    /// written anew: it is not all lines, as after a write that was cut short.
    lines: Option<usize>,
    /// The file was read and has more than the lines of this output. The next write takes that out:
    /// what comes in the place of lost output is not of its entries.
    stale: bool,
    /// The file refused a write. The entries are kept in memory from there on.
    refused: bool,
}

impl<T: Note> Default for Notes<T> {
    fn default() -> Self {
        Self {
            written: Vec::new(),
            waiting: Vec::new(),
            file: PathBuf::new(),
            lines: None,
            stale: false,
            refused: false,
        }
    }
}

impl<T: Note> Notes<T> {
    /// The entries of the log of `directory`, whose output ends at `next`. An entry past the end
    /// is of output that a power loss took.
    pub(super) fn open(directory: &Path, next: u64) -> Self {
        let file = directory.join(T::FILE);
        let mut written = Vec::new();
        let mut lines = Some(0);
        let mut stale = false;
        let text = match read::<T>(&file) {
            Ok(text) => text,
            Err(error) => {
                if error.kind() != ErrorKind::NotFound {
                    log::failure(T::NOT_READ, &error);
                    lines = None;
                }
                String::new()
            }
        };
        for line in text.split_inclusive('\n') {
            match T::parse_line(line) {
                Some(entry) if entry.from() < next => {
                    keep(&mut written, entry);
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

    /// Notes that the output from `entry.from()` on has this value. False when nothing changed.
    pub(super) fn note(&mut self, entry: T) -> bool {
        let before = self.all();
        keep(&mut self.waiting, entry);
        self.all() != before
    }

    /// Whether output before `next` has an entry that is not written.
    pub(super) fn owes(&self, next: u64) -> bool {
        self.waiting
            .first()
            .is_some_and(|entry| entry.from() < next)
    }

    /// The entries noted so far that no write has taken along yet.
    pub(super) fn waiting(&self) -> Vec<T> {
        self.waiting.clone()
    }

    /// What a write changes that leaves the log with output from `first` up to `next`: the entries
    /// of that output are written, and the ones of what is before it go. None when there is nothing
    /// to change.
    pub(super) fn prepare(&self, first: u64, next: u64) -> Option<Change<T>> {
        let ended = |entries: &[T]| {
            entries
                .iter()
                .skip(1)
                .take_while(|e| e.from() <= first)
                .count()
        };
        if !self.stale && !self.owes(next) && ended(&self.written) == 0 {
            return None;
        }
        let reached = self.waiting.iter().take_while(|entry| entry.from() < next);
        let taken: Vec<T> = reached.copied().collect();
        let mut entries = self.written.clone();
        let mut added = taken.clone();
        added.retain(|entry| keep(&mut entries, *entry));
        let ended = ended(&entries);
        entries.drain(..ended);
        let most_lines = 4 * T::MOST;
        let present = self
            .lines
            .filter(|lines| ended == 0 && lines + added.len() <= most_lines);
        let lines = if present.is_some() { &added } else { &entries };
        Some(Change {
            text: lines.iter().map(T::format_line).collect(),
            lines: present.unwrap_or(0) + lines.len(),
            anew: present.is_none(),
            file: self.file.clone(),
            refused: Cell::new(self.refused),
            taken,
            entries,
        })
    }

    /// Takes in a change that was written. An entry noted since then waits for the next write.
    pub(super) fn commit(&mut self, change: &Change<T>) {
        self.waiting.retain(|entry| !change.taken.contains(entry));
        self.written.clone_from(&change.entries);
        self.lines = Some(change.lines);
        self.stale = false;
        self.refused = change.refused.get();
    }

    /// The entries of the output from `from` on, the one in force there first. The last can be of
    /// output still to come.
    pub(super) fn since(&self, from: u64) -> Vec<T> {
        let mut entries = self.all();
        let in_force = entries.iter().rposition(|entry| entry.from() <= from);
        entries.drain(..in_force.unwrap_or(0));
        for entry in &mut entries {
            *entry = entry.with_from(entry.from().max(from));
        }
        entries
    }

    fn all(&self) -> Vec<T> {
        let mut all = self.written.clone();
        for entry in &self.waiting {
            keep(&mut all, *entry);
        }
        all
    }
}

/// What one write of the log changes in the file.
pub(super) struct Change<T: Note> {
    file: PathBuf,
    /// The lines to write, after the ones the file has or, `anew`, in their place.
    text: String,
    anew: bool,
    /// The lines the file has then.
    lines: usize,
    /// The entries the file says then.
    entries: Vec<T>,
    /// The ones of them that waited.
    taken: Vec<T>,
    /// The file refused this write or one before it.
    refused: Cell<bool>,
}

impl<T: Note> Change<T> {
    /// Writes the lines. As a record of a terminal's output they are not flushed here: after a
    /// power loss a line can be missing, and its output is then taken to have the entry before it
    /// (ADR 0224). A file that refuses them fails nothing.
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
            log::failure(T::NOT_WRITTEN, &error);
        }
    }
}

/// Adds `entry` to `entries`, in place of the ones from its offset on: an entry nothing was
/// written at is no entry of the output. False when nothing changed.
fn keep<T: Note>(entries: &mut Vec<T>, entry: T) -> bool {
    let before = entries.len();
    entries.retain(|kept| kept.from() < entry.from());
    let replaced = entries.len() < before;
    let from = entry.from();
    if entries
        .last()
        .is_some_and(|kept| kept.with_from(from) == entry)
    {
        return replaced;
    }
    entries.push(entry);
    if entries.len() > T::MOST {
        // The oldest output kept an entry for takes the oldest entry kept.
        let oldest = entries.remove(0);
        if let Some(next) = entries.first_mut() {
            *next = next.with_from(oldest.from());
        }
    }
    true
}

/// The text of `file`. A file that is longer than any this module writes is not read.
fn read<T: Note>(file: &Path) -> io::Result<String> {
    let most = 4 * T::MOST * T::LINE_BYTES;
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

#[cfg(test)]
mod tests;
