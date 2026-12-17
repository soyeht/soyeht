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
//! One call of the carrier has one [`Control`] and one [`Carrier`]: the person's cancel is for good.
//! The application builds a new pair for each of `run`, `finish` (Finish, Try again, Cancel the
//! move, Force), and the move goes on from what the engines hold. A request a later call asks again
//! and wants a new answer to (the question of what the target lacks, the parts) has a key of its own
//! call; the steps that move the move have the key of the move, whatever call sends them.

mod carrier;
mod copy;
mod machine;
mod outcome;
mod seen;
mod start;
mod steps;
mod wait;

pub use carrier::{Carrier, Checked, Choice, Control, End, Party};
pub use machine::{Inbox, Machine, Time, Wall};
pub use outcome::{Arrival, Cause, Outcome, Pause, Refused, Report};
pub use start::Decision;

#[cfg(test)]
mod tests;
