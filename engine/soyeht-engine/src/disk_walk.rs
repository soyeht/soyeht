//! The rule of ADR 0079 for work that takes as long as the disk does: a walk of a folder, the read
//! of a whole program, and what a harness reads and writes before it starts in a terminal. It runs
//! off the Core lock. The helpers that call `refuse_under_lock` (the ADR lists them) refuse a
//! thread that holds it, as `soyeht_process::run` refuses a command.

use std::io;

/// Fails on a thread that holds the Core lock.
pub(crate) fn refuse_under_lock(work: &str) -> io::Result<()> {
    match soyeht_process::forbidden() {
        Some(holder) => Err(io::Error::other(format!(
            "{work} was refused because the {holder} lock is held; it runs off that lock"
        ))),
        None => Ok(()),
    }
}
