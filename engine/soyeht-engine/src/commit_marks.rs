//! Which commits are on the disk to stay, and who waits for one (ADR 0227).
//!
//! What the engine tells anybody depends on the commits it was made from. A [`Mark`] says which: it is
//! the number of commits the engine had made at that moment. What leaves the engine takes a mark
//! ([`Marks::now`]) and does not leave before the mark is durable.
//!
//! The store runs with `synchronous=FULL` (ADR 0004), so a commit is durable when it returns: today
//! nothing waits. A mark is of this process, and is stored nowhere.

use soyeht_platform::hold_cost;
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};
use tokio::sync::watch;

/// The commits the engine had made at some moment.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Mark(u64);

/// The commits that were not durable yet, if any, when something was ready to leave.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Wait(Option<Mark>);

impl Wait {
    pub fn is_over(self) -> bool {
        self.0.is_none()
    }
}

/// The commits of one engine. Clones count the same ones.
#[derive(Clone, Default)]
pub struct Marks(Arc<Counts>);

struct Counts {
    /// The commits of the holds of the Core lock that ended.
    committed: AtomicU64,
    /// How many of them are durable.
    durable: watch::Sender<Mark>,
}

impl Default for Counts {
    fn default() -> Self {
        Self {
            committed: AtomicU64::new(0),
            durable: watch::Sender::new(Mark::default()),
        }
    }
}

impl Marks {
    /// The mark of what is made now: the commits of the holds before, and those the hold of this thread
    /// has made so far.
    pub fn now(&self) -> Mark {
        Mark(self.0.committed.load(Ordering::Acquire) + hold_cost::commits())
    }

    /// What something with `mark` has to wait for before it leaves. The commits of the hold that runs
    /// on this thread are durable too: each was when it returned.
    pub fn wait_for(&self, mark: Mark) -> Wait {
        let durable = self.0.durable.borrow().0 + hold_cost::commits();
        Wait((mark.0 > durable).then_some(mark))
    }

    /// Waits for `wait`, however long that takes.
    pub async fn durable(&self, wait: Wait) {
        let Some(mark) = wait.0 else {
            return;
        };
        // ignored: the sender is in `self`, so it cannot be gone.
        let _ = self.0.durable.subscribe().wait_for(|to| mark <= *to).await;
    }

    /// Takes in the commits of the hold that ends on this thread. The guard of the lock calls it while
    /// it still has the lock, so the next hold counts them.
    pub(crate) fn hold_ends(&self) {
        let made = hold_cost::commits();
        if made > 0 {
            let committed = self.0.committed.fetch_add(made, Ordering::AcqRel) + made;
            self.0.durable.send_replace(Mark(committed));
        }
    }
}

#[cfg(test)]
pub(crate) mod testing {
    use super::*;

    impl Marks {
        /// Commits that no flush followed yet, as a store that does not flush its commits makes them.
        pub(crate) fn commit_undurable(&self) -> Mark {
            Mark(self.0.committed.fetch_add(1, Ordering::AcqRel) + 1)
        }

        pub(crate) fn flush(&self) {
            self.0.durable.send_replace(self.now());
        }
    }
}

#[cfg(test)]
mod tests;
