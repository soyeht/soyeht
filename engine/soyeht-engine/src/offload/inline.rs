//! How the unit tests that work without threads run the steps of a job: the work as a thread that
//! holds no lock, and the apply marked as the holder of the Core lock, as in the engine. A command
//! or a guarded walk that moves into an apply is then refused there too (`soyeht_process::forbid`).

use super::Offload;
use crate::{core::Core, dispatch::Outcome, errors::Result};
use std::{panic, thread};

/// Runs `work` where nothing marks a lock: the apply of another job may have started it.
pub(super) fn off_the_lock<T: Send>(work: impl FnOnce() -> T + Send) -> T {
    thread::scope(|scope| scope.spawn(work).join())
        .unwrap_or_else(|panicked| panic::resume_unwind(panicked))
}

pub(super) fn under_the_lock<T>(apply: impl FnOnce() -> T) -> T {
    let _held = soyeht_process::forbid("Core");
    apply()
}

impl Offload {
    /// Runs both steps while the caller waits, for callers that hold no lock.
    pub(crate) fn run_inline(self, core: &mut Core) -> Result<Outcome> {
        self.run_inline_after(core, |_| {})
    }

    /// [`Offload::run_inline`] with `before` run ahead of every wait, the first one included, for
    /// a test that first ends what the wait is for.
    pub(crate) fn run_inline_after(
        self,
        core: &mut Core,
        before: impl Fn(&Core),
    ) -> Result<Outcome> {
        let mut work = self.work;
        loop {
            before(core);
            let apply = off_the_lock(work);
            match under_the_lock(|| apply(core)) {
                // A request may ask to wait again (see `resolve_offload`).
                Ok(Outcome::Offload(next)) => work = next.work,
                outcome => return outcome,
            }
        }
    }
}
