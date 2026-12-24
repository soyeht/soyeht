//! Failures that whoever is at the other end of a connection can cause as often as they like.
//!
//! A line for each would let a peer fill the disk, and hold one thread for each while the log is
//! slow to take a line. A [`Streak`](super::streak::Streak) is not enough here: it ends with a
//! success, which a peer that only fails never has, and it logs each change of kind, which a peer
//! that alternates two kinds turns into a line for each connection. [`Repeats`] keeps a count for each
//! kind: the first failure of a kind is logged at once, and after that one line a minute at most,
//! with how many there were since the last.

use super::{Failure, failure_with};
use std::{
    collections::BTreeMap,
    sync::{Mutex, PoisonError},
    time::{Duration, Instant},
};

/// How often a kind that goes on is told again.
const SUMMARY_EVERY: Duration = Duration::from_secs(60);

struct Kind {
    /// When its last line was due, and the failures since that no line has counted.
    told: Instant,
    untold: u64,
    /// A thread is writing its line now. The others count and go on: a log that takes nothing
    /// holds one thread for each kind, and no more.
    writing: bool,
}

/// The failures of one event, by kind.
#[derive(Default)]
pub struct Repeats(Mutex<BTreeMap<String, Kind>>);

impl Repeats {
    pub const fn new() -> Self {
        Self(Mutex::new(BTreeMap::new()))
    }

    /// Counts `error`, and writes `event` with its `count` and `kind` when a line is due. No lock
    /// is held while the line is written.
    pub fn failure(&self, event: &str, error: &dyn Failure) {
        let kind = error.failure_kind();
        if let Some(count) = self.count(&kind, Instant::now()) {
            failure_with(event, &[("count", &count.to_string())], error);
            self.written(&kind);
        }
    }

    /// Counts one failure of `kind`. Returns how many the line to write now tells of, and `None`
    /// when no line is due. The caller that is given a line says when it is [`written`](Self::written).
    fn count(&self, kind: &str, now: Instant) -> Option<u64> {
        let mut kinds = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(seen) = kinds.get_mut(kind) else {
            let first = Kind {
                told: now,
                untold: 0,
                writing: true,
            };
            kinds.insert(kind.to_owned(), first);
            return Some(1);
        };
        seen.untold = seen.untold.saturating_add(1);
        if seen.writing || now.duration_since(seen.told) < SUMMARY_EVERY {
            return None;
        }
        seen.told = now;
        seen.writing = true;
        Some(std::mem::take(&mut seen.untold))
    }

    fn written(&self, kind: &str) {
        let mut kinds = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(seen) = kinds.get_mut(kind) {
            seen.writing = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_kind_is_told_at_once_and_then_counted_once_a_minute() {
        let start = Instant::now();
        let repeats = Repeats::new();
        assert_eq!(repeats.count("Protocol", start), Some(1));
        repeats.written("Protocol");
        for second in 1..=50 {
            let now = start + Duration::from_secs(second);
            assert_eq!(repeats.count("Protocol", now), None);
        }
        // The next line counts every failure that no line has told of, its own included.
        let minute = start + SUMMARY_EVERY;
        assert_eq!(repeats.count("Protocol", minute), Some(51));
        repeats.written("Protocol");
        assert_eq!(repeats.count("Protocol", minute), None);
    }

    #[test]
    fn a_peer_that_alternates_kinds_gets_one_line_for_each_and_not_one_for_each_change() {
        let now = Instant::now();
        let repeats = Repeats::new();
        let mut lines = 0;
        for _ in 0..100 {
            for kind in ["Protocol", "io:BrokenPipe"] {
                if repeats.count(kind, now).is_some() {
                    repeats.written(kind);
                    lines += 1;
                }
            }
        }
        assert_eq!(lines, 2);
    }

    #[test]
    fn a_line_that_is_still_being_written_is_waited_for_by_no_other_failure() {
        let start = Instant::now();
        let repeats = Repeats::new();
        assert_eq!(repeats.count("Protocol", start), Some(1));
        // The log takes nothing, for minutes: every other failure only counts.
        for minute in 1..=5 {
            let now = start + SUMMARY_EVERY * minute;
            assert_eq!(repeats.count("Protocol", now), None);
        }
        repeats.written("Protocol");
        assert_eq!(
            repeats.count("Protocol", start + SUMMARY_EVERY * 6),
            Some(6)
        );
    }
}
