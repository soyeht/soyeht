//! The rendered view of a terminal pane's harness (contract 28, ADR 0194).
//!
//! A harness that runs in a terminal pane keeps its own record of the conversation. This crate
//! reads that record while it grows and turns it into the items a phone draws: what the person
//! said, what the harness answered, the tools it called and how they ended, a question it waits
//! on, and the end of a turn. It has no Core, no clock and no wire: the engine decides which record
//! is a pane's and when to look, and this crate does the bounded reading and the decoding.
//!
//! - [`Harness`] is one harness's descriptor: where it keeps its records, how a session id finds
//!   one, and the [`Decoder`] of its lines. A new harness is one file in `harness/` and one line in
//!   [`HARNESSES`]; its fixtures go in `tests/fixtures/<slug>/` (see `tests/fixtures.rs`).
//! - [`Served`] is a harness that keeps its conversation in a server, not in a file (OpenCode): a
//!   [`Listing`] reads its newest messages through a command of its own program, behind the same
//!   [`Source`] as a [`Tail`] and giving the same [`Draft`]s.
//! - [`Tail`] reads the new lines of one record, a bounded step at a time, and tolerates what it
//!   does not understand: an unknown kind of line, a line that is not JSON, a line that is too
//!   long. They are counted, never an error.
//! - [`View`] holds the items of one pane and answers a page of them (`seq` is a version, see
//!   [`View::apply`]).

mod draft;
mod harness;
mod listing;
mod locate;
mod shown;
mod shown_box;
mod tail;
mod view;

pub use draft::{Decoder, Draft, PermissionChoice};
pub use harness::{
    Answer, Dialog, HARNESSES, Harness, Prompt, SERVED, Served, harness, prompt, served,
};
pub use listing::Listing;
pub use locate::is_session_id;
pub use shown::{ShownDialog, ShownPrompt};
pub use shown_box::ShownBox;
pub use tail::{Source, Step, Tail};
pub use view::{Page, View, summary_cut};
