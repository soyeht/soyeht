//! Which commits are on the disk to stay, and who waits for one (ADR 0227).
//!
//! What the engine tells anybody depends on the commits it was made from. A [`Mark`] says which: it is
//! the number of commits the engine had made at that moment. A frame to a connection takes a mark
//! ([`Marks::now`]) and does not leave before the mark is durable. What goes to the supervisor, to an
//! agent's program, to a push service or to work off the lock has no mark yet.
//!
//! The store runs with `synchronous=FULL` (ADR 0004), so a commit is durable when it returns: today
//! nothing waits. A mark is of this process, and is stored nowhere.

use soyeht_platform::hold_cost;
use tokio::sync::watch;

/// The commits the engine had made at some moment.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Mark(u64);

impl Mark {
    /// Of what tells of no commit. It has no `Default`: a test lists the files that may say this.
    pub const NONE: Self = Self(0);
}

/// The commits that were not durable yet, if any, when something was ready to leave.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Wait(Option<Mark>);

impl Wait {
    /// Of what waits for no commit, as [`Mark::NONE`].
    pub const NONE: Self = Self(None);

    pub fn is_over(self) -> bool {
        self.0.is_none()
    }
}

/// The commits of one engine. Clones count the same ones. It has no `Default`, which a derived struct
/// would call without a word: a connection with a count of its own never waits.
#[derive(Clone)]
pub struct Marks(watch::Sender<Counts>);

/// Both change at once, so nobody sees a commit that is made and waits for one that is durable.
#[derive(Clone, Copy, Default)]
struct Counts {
    /// The commits of the holds of the Core lock that ended. Those made while the engine opened its
    /// store, before there was a lock, are in neither number.
    committed: u64,
    /// How many of them are durable.
    durable: u64,
    #[cfg(test)]
    lags: bool,
}

impl Counts {
    /// Whether a commit is durable when it returns.
    fn durable_at_once(self) -> bool {
        #[cfg(test)]
        if self.lags {
            return false;
        }
        true
    }
}

impl Marks {
    /// The count of an engine that starts. A test lists the files that may begin one.
    pub fn of_a_new_engine() -> Self {
        Self(watch::Sender::new(Counts::default()))
    }

    /// The mark of what is made now: the commits of the holds before, and those the hold of this thread
    /// has made so far.
    pub fn now(&self) -> Mark {
        Mark(self.0.borrow().committed + hold_cost::commits())
    }

    /// What something with `mark` has to wait for before it leaves. The commits of the hold that runs
    /// on this thread are durable too: each was when it returned.
    pub fn wait_for(&self, mark: Mark) -> Wait {
        let counts = *self.0.borrow();
        let of_this_hold = if counts.durable_at_once() {
            hold_cost::commits()
        } else {
            0
        };
        Wait((mark.0 > counts.durable + of_this_hold).then_some(mark))
    }

    /// Waits for `wait`, however long that takes.
    pub async fn durable(&self, wait: Wait) {
        let Some(mark) = wait.0 else {
            return;
        };
        // ignored: the sender is in `self`, so it cannot be gone.
        let _ = self.0.subscribe().wait_for(|to| mark.0 <= to.durable).await;
    }

    /// Takes in the commits of the hold that ends on this thread. The guard of the lock calls it while
    /// it still has the lock, so the next hold counts them.
    pub(crate) fn hold_ends(&self) {
        let made = hold_cost::commits();
        if made > 0 {
            self.0.send_modify(|counts| {
                counts.committed += made;
                if counts.durable_at_once() {
                    counts.durable = counts.committed;
                }
            });
        }
    }
}

#[cfg(test)]
pub(crate) mod testing {
    use super::*;

    impl Marks {
        /// From here on no commit is durable before [`Marks::flush`], as in a store that does not flush
        /// its commits.
        pub(crate) fn lag(&self) {
            self.0.send_modify(|counts| counts.lags = true);
        }

        /// A commit that no flush followed yet.
        pub(crate) fn commit_undurable(&self) -> Mark {
            self.0.send_modify(|counts| counts.committed += 1);
            self.now()
        }

        pub(crate) fn flush(&self) {
            self.0
                .send_modify(|counts| counts.durable = counts.committed);
        }

        pub(crate) fn flush_to(&self, mark: Mark) {
            self.0
                .send_modify(|counts| counts.durable = counts.durable.max(mark.0));
        }

        /// Whether something is held back for a flush now.
        pub(crate) fn hold_something_back(&self) -> bool {
            self.0.receiver_count() > 0
        }
    }
}

#[cfg(test)]
mod tests;
