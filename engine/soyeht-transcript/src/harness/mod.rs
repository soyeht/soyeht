//! The harnesses whose record the engine can render, one file each.
//!
//! To add one: write `harness/<slug>.rs` with a `HARNESS` constant and a [`Decoder`], list it in
//! [`HARNESSES`], and put fixtures in `tests/fixtures/<slug>/` (a `<name>.jsonl` of synthetic
//! lines and the `<name>.expected.json` of the items it must give). `tests/fixtures.rs` runs every
//! fixture of every listed harness, so a decoder without fixtures fails.

mod agy;
mod claude;
mod codex;
mod cursor;
mod gemini;

use crate::draft::Decoder;
use std::{
    io,
    path::{Path, PathBuf},
};

/// One harness's way of keeping a conversation.
pub struct Harness {
    /// The registry id of the harness, the one `Pane.terminalHarness.id` carries.
    pub id: &'static str,
    /// The name of the folder of its fixtures.
    pub slug: &'static str,
    /// The record of the session `session`, with `home` as the person's home folder: found by the
    /// exact name the harness gives it, never by the time it was written or by a title. The path is
    /// inside the folder the harness keeps its records in, or there is none (`Ok(None)`); a folder
    /// that cannot be read is an error, so the view says the record is unreadable.
    pub locate: fn(home: &Path, session: &str) -> io::Result<Option<PathBuf>>,
    /// A decoder that starts at the beginning of a record.
    pub decoder: fn() -> Box<dyn Decoder>,
}

/// Every harness that has a decoder.
pub const HARNESSES: &[Harness] = &[
    claude::HARNESS,
    codex::HARNESS,
    gemini::HARNESS,
    agy::HARNESS,
    cursor::HARNESS,
];

/// The harness with this registry id, when it has a decoder.
pub fn harness(id: &str) -> Option<&'static Harness> {
    HARNESSES.iter().find(|harness| harness.id == id)
}
