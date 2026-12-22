//! The carrier of a move (contract 26, section 10.1): the client that holds a connection to two
//! engines and moves one agent session from one to the other. The engines do not know each other;
//! this module reads from one and writes to the other with the methods of the `move` family, and
//! keeps the order that makes it safe: the source stops, the target holds an arrival that is not
//! running, the source commits, and only then does the target start.
//!
//! It is a blocking driver over two [`Machine`]s, the engine handles of contract 22, and over a
//! [`Time`] that tells the time and waits, so the whole of it runs on scripted engines and a virtual
//! clock. The order and the failures of section 8.3 are `contracts/vectors/move.json`, which the
//! Swift carrier passes too. Every step is idempotent by `moveId` and its own key, so a step that
//! was answered badly is sent again and [`Carrier::finish`] can take up a move from what the two
//! engines say, whoever started it.
//!
//! **Lifecycle.** One [`Carrier`] serves one move, for as long as the sheet or the banner of that
//! move is open: what it learned of the engines (when the target last failed to answer, which the
//! wait before a forced release counts from) and that the person is forcing the source's release
//! (which stops a run that is still starting the target) belong to it, so they outlive every call.
//! Each call (`run`, and each `finish`: Finish, Try again, Cancel the move, Force) takes its own
//! [`Control`], the person's "Cancel" of that call, which is for good: after a cancel the next call
//! gets a new `Control` on the same carrier. A call may be made while another runs (a force while
//! `run` is sending `move.start`), and the engines hold the move, so nothing is lost with either.
//! A request a later call asks again and wants a new answer to (the question of what the target
//! lacks, the parts) has a key of its call; the steps that move the move have the key of the move,
//! whatever call sends them.

mod carrier;
mod copy;
mod held;
mod machine;
pub mod menu;
mod mover;
mod outcome;
mod seen;
mod sheet;
mod start;
mod steps;
mod wait;
pub(crate) mod words;

pub use carrier::{Carrier, Checked, Choice, Control, End, Party};
pub use held::{Act, Computer, Computers, Held, begin, finds_again, pane_entry};
pub use machine::{Inbox, Machine, Time, Unreached, Wall, offers_session_move};
pub use mover::{Mover, Side, Update};
pub use outcome::{Arrival, Cause, Outcome, Pause, Refused, Report};
pub use sheet::{Action, Candidate, Ended, Project, Readiness, Sheet, Stage};
pub use start::Decision;
pub use words::{
    Names, ago, arrived, fill, phase, record, refusal, sending, stays_behind, unfinished, warning,
    what_goes,
};

#[cfg(test)]
mod tests;
