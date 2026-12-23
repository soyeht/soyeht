//! Bounded source-control snapshots for editor buffers, and the git work of carrying a session
//! to another machine.
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]

pub mod carry;
mod diff;
mod error;
mod model;
mod port;
mod service;

pub use error::{Error, Result};
pub use model::{Blame, Diff, Hunk, Line, LineKind};
pub use port::{CommandPort, GitEnvironment, SystemGit};
pub use service::Service;
