//! When a document is counted while it is written, as on the Mac: once the text has been still for
//! a moment, and once a second while it never is. The cases are `counting` of
//! `contracts/vectors/writing.json`, which the Swift client passes too.

use soyeht_protocol::client_policy::{WRITING_COUNT_EVERY_MS, WRITING_COUNT_STILL_MS};
use std::time::{Duration, Instant};

const STILL: Duration = Duration::from_millis(WRITING_COUNT_STILL_MS);
const EVERY: Duration = Duration::from_millis(WRITING_COUNT_EVERY_MS);
const MAX_RETRIES: u32 = 5;

fn retry_delay(retries: u32) -> Duration {
    (EVERY + STILL) * 2 * (1 << retries.min(MAX_RETRIES))
}

#[derive(Debug, Clone, Default)]
struct Clock {
    /// The first change that no count was asked for.
    waiting_since: Option<Instant>,
    last_asked: Option<Instant>,
}

impl Clock {
    /// The text changed: when to ask for its count. At a time that is past, at once; after it,
    /// only if no other change comes first and the engine has every edit by then.
    fn changed(&mut self, now: Instant) -> Instant {
        let since = *self.waiting_since.get_or_insert(now);
        let earliest = self.last_asked.map_or(now, |asked| asked + EVERY);
        earliest.max((now + STILL).min(since + EVERY))
    }

    fn asked(&mut self, now: Instant) {
        self.waiting_since = None;
        self.last_asked = Some(now);
    }
}

/// The count of one open document.
#[derive(Debug, Clone, Default)]
pub(super) struct Count {
    clock: Clock,
    /// The revision last seen here: a text that has another one changed.
    seen: Option<String>,
    due: Option<Instant>,
    /// A count is on its way. The next one waits for its answer.
    asking: bool,
    /// Failed initial counts retried for the same revision.
    retries: u32,
}

impl Count {
    /// Whether to ask now for the count of `revision`, the text the engine has. `unsent` says
    /// that edits are on their way, which hold a count back unless it is late: the engine would
    /// answer for a text that is already past.
    pub fn is_due(&mut self, revision: &str, unsent: bool, now: Instant) -> bool {
        let mut late = false;
        if self.seen.as_deref() != Some(revision) {
            // The first text is the one the document opened with.
            let due = match self.seen {
                Some(_) => self.clock.changed(now),
                None => now,
            };
            late = self.seen.is_some() && due <= now;
            self.seen = Some(revision.to_owned());
            self.due = Some(due);
            self.retries = 0;
        }
        if self.asking || !self.due.is_some_and(|due| due <= now) || (unsent && !late) {
            return false;
        }
        self.due = None;
        self.clock.asked(now);
        self.asking = true;
        true
    }

    /// The count came, or could not be made. One that failed is asked for again only once the
    /// text changes.
    pub fn answered(&mut self) {
        self.asking = false;
        self.retries = 0;
    }

    /// The initial count failed: schedule a backoff retry so slides and styles do not stay empty
    /// until the person edits the document.
    pub fn retry(&mut self) {
        self.asking = false;
        if self.retries < MAX_RETRIES
            && let Some(asked) = self.clock.last_asked
        {
            self.due = Some(asked + retry_delay(self.retries));
            self.retries += 1;
        }
    }

    /// The count came for a text that edits on their way change: the same revision is asked for
    /// again when none is left.
    pub fn again(&mut self) {
        self.answered();
        self.due = self.clock.last_asked.map(|asked| asked + EVERY);
    }

    /// The text at `revision` is counted already.
    pub fn is_known(&mut self, revision: &str) {
        self.seen = Some(revision.to_owned());
        self.due = None;
        self.retries = 0;
    }

    /// When a count is asked for if nothing else happens.
    pub fn next(&self) -> Option<Instant> {
        self.due.filter(|_| !self.asking)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{cases, text};

    /// An edit on its way holds a count back until its answer.
    #[test]
    fn a_document_is_counted_when_the_vector_says() {
        for case in cases("writing", "counting") {
            let start = Instant::now();
            let mut count = Count::default();
            count.is_known("0");
            let (mut counts, mut on_their_way, mut revision) = (Vec::new(), 0, 0);
            let mut ask = |count: &mut Count, revision: i32, unsent: bool, at: Instant| {
                if count.is_due(&revision.to_string(), unsent, at) {
                    count.answered();
                    let at = u64::try_from(at.duration_since(start).as_millis()).unwrap();
                    counts.push(at);
                }
            };
            for event in case["events"].as_array().unwrap() {
                let at = start + Duration::from_millis(event["at"].as_u64().unwrap());
                if let Some(due) = count.next().filter(|due| *due < at) {
                    ask(&mut count, revision, on_their_way > 0, due);
                }
                match text(&event["is"]) {
                    "key" => {
                        on_their_way += 1;
                        continue;
                    }
                    "answer" => on_their_way -= 1,
                    other => assert_eq!(other, "change"),
                }
                revision += 1;
                ask(&mut count, revision, on_their_way > 0, at);
            }
            if let Some(due) = count.next() {
                ask(&mut count, revision, false, due);
            }
            let expected: Vec<u64> = case["counts"]
                .as_array()
                .unwrap()
                .iter()
                .map(|at| at.as_u64().unwrap())
                .collect();
            assert_eq!(counts, expected, "{}", text(&case["name"]));
        }
    }

    #[test]
    fn a_document_that_opens_is_counted_at_once_and_one_count_waits_for_another() {
        let now = Instant::now();
        let mut count = Count::default();
        assert!(count.is_due("1", false, now));
        assert!(!count.is_due("2", false, now + EVERY * 2));
        assert_eq!(count.next(), None, "the answer comes first");
        count.answered();
        assert!(count.is_due("2", false, now + EVERY * 3));
    }
}
