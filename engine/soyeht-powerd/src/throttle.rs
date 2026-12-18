//! A log line that can repeat without end (a refused peer, a failed accept) is written once, and
//! then as a count once a window: a program that connects in a loop cannot fill the disk of a
//! root daemon whose log nothing else watches.

use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

pub struct Throttle {
    window: Duration,
    last: Option<Instant>,
    suppressed: u64,
}

impl Throttle {
    pub fn new(window: Duration) -> Self {
        Self {
            window,
            last: None,
            suppressed: 0,
        }
    }

    /// Notes one occurrence at `now`. Returns how many occurrences the line to write stands for
    /// (one for the first), or none while the window of the last line is still open.
    pub fn note(&mut self, now: Instant) -> Option<u64> {
        self.suppressed += 1;
        match self.last {
            Some(last) if now.duration_since(last) < self.window => None,
            _ => {
                self.last = Some(now);
                Some(std::mem::take(&mut self.suppressed))
            }
        }
    }
}

/// One [`Throttle`] for each kind of a line, so a flood of one kind does not hide the first line of
/// another and each counted line stands for its own kind.
pub struct Throttles {
    window: Duration,
    by_kind: HashMap<String, Throttle>,
}

impl Throttles {
    pub fn new(window: Duration) -> Self {
        Self {
            window,
            by_kind: HashMap::new(),
        }
    }

    /// As [`Throttle::note`], for the line of `kind`.
    pub fn note(&mut self, kind: &str, now: Instant) -> Option<u64> {
        let window = self.window;
        self.by_kind
            .entry(kind.to_owned())
            .or_insert_with(|| Throttle::new(window))
            .note(now)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_occurrence_is_written_and_the_rest_are_counted_until_the_window_ends() {
        let start = Instant::now();
        let mut throttle = Throttle::new(Duration::from_secs(60));
        assert_eq!(throttle.note(start), Some(1));
        for second in 1..60 {
            assert_eq!(throttle.note(start + Duration::from_secs(second)), None);
        }
        assert_eq!(
            throttle.note(start + Duration::from_secs(60)),
            Some(60),
            "59 held back and this one"
        );
        assert_eq!(throttle.note(start + Duration::from_secs(61)), None);
    }

    #[test]
    fn each_kind_has_its_own_window_and_count() {
        let start = Instant::now();
        let mut throttles = Throttles::new(Duration::from_secs(60));
        assert_eq!(throttles.note("user", start), Some(1));
        assert_eq!(throttles.note("user", start), None);
        assert_eq!(
            throttles.note("code", start),
            Some(1),
            "a new kind is written at once"
        );
        assert_eq!(throttles.note("user", start), None);
        let later = start + Duration::from_secs(60);
        assert_eq!(
            throttles.note("user", later),
            Some(3),
            "the user line counts only users"
        );
        assert_eq!(throttles.note("code", later), Some(1));
    }
}
