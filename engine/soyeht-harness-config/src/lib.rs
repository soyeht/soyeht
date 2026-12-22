//! Adds Soyeht's entries to a harness's configuration file, which the person owns, and takes them
//! out again. Pure: bytes in, bytes out, with no file, process or clock.
//!
//! The person's file is never written again from its values. An entry is spliced in at a byte
//! range and removed the same way, so every other byte stays as it was, and inserting and then
//! removing gives back the original file.
//!
//! Two formats. In JSON an entry is one element of an event's array under `hooks`; the file must
//! be strict JSON (a comment or a trailing comma is a refusal). In TOML an entry is a block of
//! tables written at the end of the file; comments are part of that format and stay.

#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]

mod json;
mod json_text;
mod signature;
mod tables;
mod text;

#[cfg(test)]
mod tests;

use std::fmt;
use std::ops::Range;

use serde::{Deserialize, Serialize};

/// The file's format.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Format {
    Json,
    Toml,
}

/// How a handler of Soyeht's is recognised in a file, with no record of what was written: a
/// hook's handler or a server's table whose `command` names `program`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Signature {
    /// The absolute path of the program, as the file holds it.
    pub program: String,
    /// The argument that tells a hook of Soyeht's apart. With `None` the command is the program
    /// and nothing else (a server's table).
    pub marker: Option<String>,
}

/// One element for an event's array under `hooks`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hook {
    pub event: String,
    /// The element as JSON text (an object); the harness decides its shape.
    pub value: String,
}

/// What to add.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Additions {
    Json(Vec<Hook>),
    /// Blocks of TOML, each starting with a table header. An array-of-tables block holds the whole
    /// element: its `[[header]]` and the tables under it.
    Toml(Vec<String>),
}

/// The file before the insertion.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum Prior {
    /// There was none.
    Absent,
    /// It held only white space.
    Blank(String),
    Content,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum Written {
    Json(json::Written),
    Toml(Vec<tables::Block>),
}

/// What an insertion wrote: the text, the place and the containers it had to create. The caller
/// keeps it and gives it back to [`remove`] and [`state`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Record {
    pub(crate) prior: Prior,
    pub(crate) ours: Vec<Signature>,
    pub(crate) written: Written,
}

/// A file with the entries added.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Insertion {
    pub bytes: Vec<u8>,
    pub record: Record,
    /// The ranges of the added bytes in `bytes`, without a byte-order mark.
    pub(crate) added: Vec<Range<usize>>,
}

/// What to do with the file after a removal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    Write(Vec<u8>),
    /// The insertion created the file and nothing else is in it.
    Delete,
}

/// An entry that was not removed, because the person changed it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Kept {
    /// The place, as a dotted path (`hooks.Stop`).
    pub at: String,
    /// Its line in the file that was given.
    pub line: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Removal {
    pub outcome: Outcome,
    pub kept: Vec<Kept>,
}

/// The recorded entries in a file, as they are now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// Every entry is there as it was written.
    Intact,
    /// At least one entry is gone and none is changed.
    Missing,
    /// At least one entry is there but was changed.
    Changed,
}

/// Why a file is left untouched.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reason {
    NotUtf8,
    DoesNotParse,
    DuplicateKey,
    /// The root of a JSON file is not an object.
    RootNotObject,
    /// `hooks`, or a table on the way to an entry, has a shape that cannot take it.
    HooksShape,
    /// An entry of Soyeht's is already there.
    AlreadyPresent,
    /// A table of that name is already there and is not Soyeht's.
    NameTaken,
    /// The entry to add is not usable: the caller's mistake, not the person's.
    BadEntry,
}

/// A refusal, with the line of the file that causes it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Refusal {
    pub line: usize,
    pub reason: Reason,
}

impl Refusal {
    pub(crate) fn new(line: usize, reason: Reason) -> Self {
        Self { line, reason }
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        let reason = match self.reason {
            Reason::NotUtf8 => "the file is not UTF-8",
            Reason::DoesNotParse => "the file does not parse",
            Reason::DuplicateKey => "a key is there twice",
            Reason::RootNotObject => "the file does not hold an object",
            Reason::HooksShape => "`hooks` has another shape",
            Reason::AlreadyPresent => "an entry of Soyeht's is already there",
            Reason::NameTaken => "a table of that name is already there",
            Reason::BadEntry => "the entry to add is not usable",
        };
        write!(out, "line {}: {reason}", self.line)
    }
}

impl std::error::Error for Refusal {}

/// Adds the entries to a file (`None` when there is none). Refused when a handler matching `ours`
/// is already there, so an entry is never doubled.
pub fn insert(
    file: Option<&[u8]>,
    additions: &Additions,
    ours: &[Signature],
) -> Result<Insertion, Refusal> {
    match additions {
        Additions::Json(hooks) => json::insert(file, hooks, ours),
        Additions::Toml(blocks) => tables::insert(file, blocks, ours),
    }
}

/// Removes the recorded entries. One the person changed stays and is reported.
pub fn remove(file: &[u8], record: &Record) -> Result<Removal, Refusal> {
    match &record.written {
        Written::Json(written) => json::remove(file, record, written),
        Written::Toml(blocks) => tables::remove(file, record, blocks),
    }
}

/// Removes every handler that matches `ours`, for when there is no record.
pub fn remove_by_signature(
    file: &[u8],
    format: Format,
    ours: &[Signature],
) -> Result<Removal, Refusal> {
    match format {
        Format::Json => json::remove_matching(file, ours),
        Format::Toml => tables::remove_matching(file, ours),
    }
}

/// Where the recorded entries stand in a file.
pub fn state(file: &[u8], record: &Record) -> Result<State, Refusal> {
    match &record.written {
        Written::Json(written) => json::state(file, record, written),
        Written::Toml(blocks) => tables::state(file, record, blocks),
    }
}

/// The added lines of an insertion (marked `+`) with a few lines around them, for the person to
/// read before they agree.
pub fn show_change(insertion: &Insertion) -> String {
    let text = text::without_mark(&insertion.bytes);
    text::show(&String::from_utf8_lossy(text), &insertion.added)
}
