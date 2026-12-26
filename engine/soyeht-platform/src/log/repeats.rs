//! Failures that whoever is at the other end of a connection can cause as often as they like.
//!
//! A line for each would let a peer fill the disk, and hold one thread for each while the log is
//! slow to take a line. A [`Streak`](super::streak::Streak) is for something this program retries:
//! it ends with a success, which a peer that only fails never has, and it logs each change of
//! kind, which a peer that alternates two kinds turns into a line for each connection.
//!
//! [`Repeats`] keeps a count for each kind. The first failure of a kind is told at once, and those
//! after it in one line at the end of each minute that had any, with how many they were and the
//! `seconds` since the line before. The line of a burst is written even when nothing fails after it.
//!
//! One thread at most tells of a kind: it waits for the minute to end, writes and goes away when
//! there is nothing left to tell. It is never the thread that failed, so a log that takes nothing
//! stops no caller, and it holds the count alone, nothing of the connection. The process does not
//! wait for it when it ends, and what was not told by then is lost.

use super::{Failure, event};
use std::{
    collections::BTreeMap,
    sync::{Mutex, PoisonError},
    thread,
    time::{Duration, Instant},
};

/// How often a kind that goes on is told again.
const SUMMARY_EVERY: Duration = Duration::from_secs(60);

#[derive(Default)]
struct Kind {
    /// When its last line was due.
    told: Option<Instant>,
    /// The failures that no line has told of.
    untold: u64,
    /// A thread tells of this kind. The others only count.
    telling: bool,
}

/// What the thread that tells of a kind does next.
#[derive(Debug, PartialEq, Eq)]
enum Next {
    /// The minute since the last line is not over.
    Wait(Duration),
    /// A line is due: how many failures it tells of, in how many seconds since the line before.
    Write { count: u64, seconds: u64 },
}

/// The failures of one event, by kind. It lives in a static, one for each event. The kinds are the
/// labels of [`Failure`], which are few.
pub struct Repeats {
    event: &'static str,
    kinds: Mutex<BTreeMap<String, Kind>>,
}

impl Repeats {
    pub const fn new(event: &'static str) -> Self {
        Self {
            event,
            kinds: Mutex::new(BTreeMap::new()),
        }
    }

    /// Counts `error`, and sees that a line tells of it. It writes nothing itself.
    pub fn failure(&'static self, error: &dyn Failure) {
        let kind = error.failure_kind();
        if !self.count(&kind) {
            return;
        }
        let told = kind.clone();
        let started = thread::Builder::new()
            .name("log-repeats".into())
            .spawn(move || {
                self.tell(&told, Instant::now, thread::sleep, |count, seconds| {
                    event(
                        self.event,
                        &[
                            ("count", &count.to_string()),
                            ("seconds", &seconds.to_string()),
                            ("kind", &told),
                        ],
                    );
                });
            });
        if started.is_err() {
            // Out of threads: the count stays, and the next failure of the kind tries again.
            self.of(&kind, |seen| seen.telling = false);
        }
    }

    fn of<T>(&self, kind: &str, look: impl FnOnce(&mut Kind) -> T) -> T {
        let mut kinds = self.kinds.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(seen) = kinds.get_mut(kind) {
            return look(seen);
        }
        look(kinds.entry(kind.to_owned()).or_default())
    }

    /// Counts one failure of `kind`. True when no thread tells of the kind: the caller starts one.
    fn count(&self, kind: &str) -> bool {
        self.of(kind, |seen| {
            seen.untold = seen.untold.saturating_add(1);
            !std::mem::replace(&mut seen.telling, true)
        })
    }

    /// What there is to do for `kind` at `now`. `None` when every failure has been told: the
    /// thread is done, and the next failure starts another.
    fn next(&self, kind: &str, now: Instant) -> Option<Next> {
        self.of(kind, |seen| {
            if seen.untold == 0 {
                seen.telling = false;
                return None;
            }
            let since = seen.told.map(|told| now.duration_since(told));
            if let Some(left) = since.and_then(|since| SUMMARY_EVERY.checked_sub(since))
                && !left.is_zero()
            {
                return Some(Next::Wait(left));
            }
            seen.told = Some(now);
            Some(Next::Write {
                count: std::mem::take(&mut seen.untold),
                seconds: since.map_or(0, |since| since.as_secs()),
            })
        })
    }

    /// Tells of the failures of `kind` until there are none left. No lock is held while it waits or
    /// writes.
    fn tell(
        &self,
        kind: &str,
        now: impl Fn() -> Instant,
        wait: impl Fn(Duration),
        write: impl Fn(u64, u64),
    ) {
        while let Some(next) = self.next(kind, now()) {
            match next {
                Next::Wait(left) => wait(left),
                Next::Write { count, seconds } => write(count, seconds),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};

    const KIND: &str = "Protocol";

    /// The `count` and the `seconds` of each line.
    type Lines = Vec<(u64, u64)>;

    /// The lines the thread of [`KIND`] writes until it is done, on a clock that only its waits and
    /// `writing` move. `writing` is called as each line is written.
    fn told(repeats: &Repeats, clock: &Cell<Instant>, writing: impl Fn(usize)) -> Lines {
        let lines = RefCell::new(Vec::new());
        repeats.tell(
            KIND,
            || clock.get(),
            |left| clock.set(clock.get() + left),
            |count, seconds| {
                lines.borrow_mut().push((count, seconds));
                writing(lines.borrow().len());
            },
        );
        lines.into_inner()
    }

    /// The lines of a kind whose first failure starts its thread at once, and the clock and the
    /// counts they leave behind.
    fn first(writing: impl Fn(&Repeats, &Cell<Instant>, usize)) -> (Repeats, Cell<Instant>, Lines) {
        let (repeats, clock) = (Repeats::new("test.failed"), Cell::new(Instant::now()));
        assert!(repeats.count(KIND));
        let lines = told(&repeats, &clock, |line| writing(&repeats, &clock, line));
        (repeats, clock, lines)
    }

    #[test]
    fn a_burst_that_silence_follows_is_told_when_the_minute_ends() {
        let (repeats, clock, lines) = first(|_, _, _| {});
        assert_eq!(lines, [(1, 0)]);
        // Ten seconds later many more fail, and then nothing does. The first of them starts the one
        // thread that waits.
        clock.set(clock.get() + Duration::from_secs(10));
        let started = (0..10_000).filter(|_| repeats.count(KIND)).count();
        assert_eq!(started, 1);
        assert_eq!(told(&repeats, &clock, |_| {}), [(10_000, 60)]);
    }

    #[test]
    fn a_minute_in_which_nothing_was_counted_has_no_line() {
        // The thread goes away with its line, and nobody waits for a minute with nothing in it.
        let (repeats, clock, _) = first(|_, _, _| {});
        clock.set(clock.get() + SUMMARY_EVERY * 3);
        assert_eq!(repeats.next(KIND, clock.get()), None);
        // One that fails after that is told at once, and says since when.
        assert!(repeats.count(KIND));
        assert_eq!(told(&repeats, &clock, |_| {}), [(1, 180)]);
    }

    #[test]
    fn a_failure_that_goes_on_has_one_line_a_minute() {
        let (_, _, lines) = first(|repeats, _, line| {
            if line < 4 {
                assert!((0..500).all(|_| !repeats.count(KIND)));
            }
        });
        assert_eq!(lines, [(1, 0), (500, 60), (500, 60), (500, 60)]);
    }

    #[test]
    fn a_log_that_takes_nothing_holds_one_thread_and_loses_no_count() {
        let (_, _, lines) = first(|repeats, clock, line| {
            // The first line takes five minutes to be written, and failures go on meanwhile.
            for _ in 0..if line == 1 { 5 } else { 0 } {
                clock.set(clock.get() + SUMMARY_EVERY);
                assert!(!repeats.count(KIND), "a second thread for the kind");
            }
        });
        assert_eq!(lines, [(1, 0), (5, 300)]);
    }

    #[test]
    fn a_change_of_kind_does_not_buy_a_line() {
        let now = Instant::now();
        let repeats = Repeats::new("test.failed");
        let mut lines = 0;
        for _ in 0..100 {
            for kind in [KIND, "io:BrokenPipe"] {
                repeats.count(kind);
                if matches!(repeats.next(kind, now), Some(Next::Write { .. })) {
                    lines += 1;
                }
            }
        }
        assert_eq!(lines, 2);
    }
}
