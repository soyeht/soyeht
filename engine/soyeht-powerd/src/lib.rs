#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]

//! The power helper of a Mac (ADR 0193, "The helper (macOS)"): a small program that runs as root
//! under launchd and sets the system's sleep-disabled flag, which is what keeps a laptop running
//! with its lid closed, for as long as the engine asks and no longer.
//!
//! - [`controller`]: when the flag is on and who clears it, the marker rule included. No system call.
//! - [`server`]: the Unix socket, the bounded lines and the heartbeat clock.
//! - [`admission`]: who is let in, as pure rules.
//! - [`marker`]: the file that says the flag is the helper's.
//! - [`folders`]: the helper's own folders, and how an uninstall deletes them.
//! - `macos`: the system calls: the flag, the console user, the peer's credentials and code
//!   signature, the heat.
//!
//! The words spoken on the socket are `soyeht_platform::power::helper`, which the engine uses too.

pub mod admission;
pub mod controller;
#[cfg(test)]
mod fakes;
#[cfg(unix)]
pub mod folders;
#[cfg(unix)]
pub mod marker;
#[cfg(unix)]
pub mod server;
#[cfg(unix)]
pub mod throttle;

#[cfg(target_os = "macos")]
pub mod macos;
