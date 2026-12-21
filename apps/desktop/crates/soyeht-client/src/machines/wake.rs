//! Noticing that the client's system slept (contract 22, section 8). The system tells a program of
//! no portable event for it, so the client reads the clock it already ticks by: a tick that comes
//! much later than it was due, on the wall clock, which keeps counting while the system sleeps,
//! means the system was away. A change of the clock reads the same and costs one probe.

use std::time::{Duration, SystemTime};

/// How late a tick must be to be a sleep. A busy machine delays a tick by less.
const GAP: Duration = Duration::from_secs(8);

pub struct Clock {
    last: SystemTime,
}

impl Clock {
    pub fn starting(at: SystemTime) -> Self {
        Self { last: at }
    }

    /// A tick at `now`: whether the system woke since the last one.
    pub fn woke(&mut self, now: SystemTime) -> bool {
        let gap = now.duration_since(self.last).unwrap_or_default();
        self.last = now;
        gap > GAP
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tick_far_past_its_time_is_a_wake_and_one_a_little_late_is_not() {
        let start = SystemTime::UNIX_EPOCH + Duration::from_secs(1000);
        let mut clock = Clock::starting(start);
        assert!(!clock.woke(start + Duration::from_secs(1)));
        assert!(!clock.woke(start + Duration::from_secs(4)));
        assert!(clock.woke(start + Duration::from_secs(600)));
        assert!(
            !clock.woke(start + Duration::from_secs(601)),
            "once, not at every tick after it"
        );
        assert!(!clock.woke(start), "a clock set back is no wake");
    }
}
