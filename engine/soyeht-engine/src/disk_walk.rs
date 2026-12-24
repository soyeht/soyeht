//! The rule of ADR 0079 for work that takes as long as the disk does: a walk of a folder, the read
//! of a whole program, and what a harness reads and writes before it starts in a terminal. It runs
//! off the Core lock. The helpers that call `refuse_under_lock` (the ADR lists them) refuse a thread
//! that holds it, as `soyeht_process::run` refuses a command. A walk of theirs that the ADR accepts
//! under the lock says which one it is, and `Accepted` lists them all.

use std::{cell::Cell, io};

/// The walks ADR 0079 accepts under the lock ("What still runs under the lock").
#[derive(Clone, Copy)]
pub(crate) enum Accepted {
    /// One level of a folder the project panel shows, read again after a file event, or once a
    /// second where the system gives no events.
    WatchedFolder,
    /// The project's files, listed by the plan of a replacement: the buffers, the disk and the
    /// journal have to agree.
    Replacement,
}

thread_local! {
    static ACCEPTED: Cell<Option<Accepted>> = const { Cell::new(None) };
}

/// Fails on a thread that holds the Core lock, unless it is inside `accept`.
pub(crate) fn refuse_under_lock(work: &str) -> io::Result<()> {
    match soyeht_process::forbidden() {
        Some(holder) if ACCEPTED.get().is_none() => Err(io::Error::other(format!(
            "{work} was refused because the {holder} lock is held; it runs off that lock"
        ))),
        _ => Ok(()),
    }
}

/// Runs `walk`, which ADR 0079 accepts under the lock as `walk_kind`. The kind says why to the reader:
/// it is not compared with the walk, and every helper that `walk` calls goes through.
pub(crate) fn accept<T>(walk_kind: Accepted, walk: impl FnOnce() -> T) -> T {
    struct Restore(Option<Accepted>);
    impl Drop for Restore {
        fn drop(&mut self) {
            ACCEPTED.set(self.0);
        }
    }
    let _restore = Restore(ACCEPTED.replace(Some(walk_kind)));
    walk()
}
