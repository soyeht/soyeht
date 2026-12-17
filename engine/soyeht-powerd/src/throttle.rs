//! A log line that can repeat without end (a refused peer, a failed accept) is written once, and
//! then as a count once a window: a program that connects in a loop cannot fill the disk of a
//! root daemon whose log nothing else watches.

use std::time::{Duration, Instant};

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
}
