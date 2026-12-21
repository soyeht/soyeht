//! The harnesses whose record the engine can render, one file each.
//!
//! To add one: write `harness/<slug>.rs` with a `HARNESS` constant and a [`Decoder`], list it in
//! [`HARNESSES`], and put fixtures in `tests/fixtures/<slug>/` (a `<name>.jsonl` of synthetic
//! lines and the `<name>.expected.json` of the items it must give). `tests/fixtures.rs` runs every
//! fixture of every listed harness, so a decoder without fixtures fails.
//!
//! A harness with no record file (its conversation is in a server) is a [`Served`] one: one file,
//! one line in [`SERVED`], and `tests/fixtures/<slug>/<name>.json` of a synthetic listing and the
//! `<name>.expected.json` of the items it must give (`tests/served.rs`).

mod agy;
mod claude;
mod codex;
mod cursor;
mod gemini;
mod opencode;

use crate::{draft::Decoder, listing::Listing, locate::is_session_id};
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

/// A harness that keeps its conversation in a server, not in a file: there is no record to find,
/// and what it says is read through a command of its own program ([`Listing`]).
pub struct Served {
    /// The registry id of the harness, the one `Pane.terminalHarness.id` carries.
    pub id: &'static str,
    /// The name of the folder of its fixtures.
    pub slug: &'static str,
    /// The arguments of its program that print the newest `limit` messages of the session `session`.
    args: fn(session: &str, limit: usize) -> Vec<String>,
    /// A decoder that starts at the oldest message it is given.
    pub decoder: fn() -> Box<dyn Decoder>,
}

impl Served {
    /// The follower of the session `session`, run with `program`, the harness's own program as the
    /// engine found it. A session id that could not stand in a request path has none.
    pub fn listing(&self, program: PathBuf, session: &str) -> Option<Listing> {
        is_session_id(session).then(|| Listing::new(program, session, self.args, self.decoder))
    }
}

/// Every harness that is read from a server.
pub const SERVED: &[Served] = &[opencode::SERVED];

/// The served harness with this registry id, when it has a decoder.
pub fn served(id: &str) -> Option<&'static Served> {
    SERVED.iter().find(|harness| harness.id == id)
}
