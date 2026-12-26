//! How often the avatar is drawn and at what size, from what drawing it has cost.
//!
//! How often a face is stepped is `tempo`'s rule. The size is what the view shows, no more than `WIDEST` (the largest picture
//! until the cost of a frame on Windows is measured), and no more than the processor time of the
//! drawing thread allows: a frame that took more than three fifths of the time it had makes the
//! next pictures a quarter narrower, and when the frames have taken less than a third of it for
//! three seconds the picture grows back by a third. A face that waits has more time between two
//! steps than one that moves at the full rate, and is not given a larger picture for it. The cost is the thread's processor time
//! (`soyeht_platform::cpu`), which a host busy with other work does not inflate the way the
//! clock does; where the system does not say it, the clock is used.

use crate::tempo::Tempo;
use std::time::Duration;

/// The widest picture drawn, in pixels across, until a frame is measured on Windows.
pub const WIDEST: u32 = 2 * 256;
/// The narrowest: a view the size of a thumbnail is not drawn smaller.
pub const NARROWEST: u32 = 64;
/// A frame that cost more than this share of its interval is an overrun.
const OVERRUN: f64 = 0.6;
/// Frames that cost less than this share of their interval are quiet.
const QUIET: f64 = 0.3;
/// How long the frames stay quiet before the picture grows back.
const GROW_AFTER: Duration = Duration::from_secs(3);

/// What to draw next: the time to the frame after it, and the width of the picture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pace {
    pub interval: Duration,
    pub width: u32,
}

/// The largest width the cost of the frames has left, and how long they have been quiet.
#[derive(Debug, Clone, Copy)]
pub struct Pacer {
    cap: u32,
    calm: Duration,
}

impl Default for Pacer {
    fn default() -> Self {
        Self {
            cap: WIDEST,
            calm: Duration::ZERO,
        }
    }
}

impl Pacer {
    /// The pace for a view that shows `wanted` pixels across and is stepped every `interval`.
    pub fn next(&self, wanted: u32, interval: Duration) -> Pace {
        Pace {
            interval,
            width: wanted.clamp(NARROWEST, self.cap.max(NARROWEST)),
        }
    }

    /// Takes in what a frame drawn at `pace` cost the drawing thread. `steps` is how many steps of
    /// the runtime the picture stands for, the ones that were not drawn and its own (an idle face
    /// is drawn every other step): the quiet time counts steps, not pictures.
    pub fn record(&mut self, pace: Pace, cost: Duration, steps: u32) {
        let share = cost.as_secs_f64() / pace.interval.as_secs_f64();
        let full = Tempo::Attentive.interval().unwrap_or(pace.interval);
        let quiet = cost.as_secs_f64() / pace.interval.min(full).as_secs_f64();
        if share > OVERRUN {
            self.cap = (pace.width * 3 / 4).max(NARROWEST);
            self.calm = Duration::ZERO;
        } else if quiet < QUIET {
            self.calm += pace.interval * steps.max(1);
            if self.calm >= GROW_AFTER {
                self.cap = (self.cap * 4 / 3).min(WIDEST);
                self.calm = Duration::ZERO;
            }
        } else {
            self.calm = Duration::ZERO;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SLOW: Duration = Duration::from_millis(30);
    const FAST: Duration = Duration::from_millis(2);

    /// The time between two steps of a face that moves at the full rate, and of one that speaks.
    fn full() -> Duration {
        Tempo::Attentive.interval().unwrap()
    }

    fn speaking() -> Duration {
        Tempo::Speaking.interval().unwrap()
    }

    #[test]
    fn a_waiting_face_is_not_given_a_larger_picture_for_its_longer_interval() {
        let waiting = Tempo::Idle.interval().unwrap();
        let mut pacer = Pacer::default();
        pacer.record(pacer.next(WIDEST, full()), SLOW, 1);
        let narrow = pacer.next(WIDEST, full()).width;
        // 12 ms is under a third of the 100 ms between two steps and not of 33 ms.
        for _ in 0..100 {
            pacer.record(pacer.next(WIDEST, waiting), Duration::from_millis(12), 1);
        }
        assert_eq!(pacer.next(WIDEST, full()).width, narrow);
    }

    #[test]
    fn the_picture_is_what_the_view_shows_within_the_limits() {
        let pacer = Pacer::default();
        assert_eq!(pacer.next(300, full()).width, 300);
        assert_eq!(pacer.next(4000, full()).width, WIDEST);
        assert_eq!(pacer.next(10, full()).width, NARROWEST);
    }

    #[test]
    fn a_frame_that_overran_makes_the_next_pictures_narrower_down_to_a_floor() {
        let mut pacer = Pacer::default();
        let mut width = WIDEST;
        for _ in 0..20 {
            let pace = pacer.next(WIDEST, speaking());
            assert!(pace.width <= width);
            width = pace.width;
            pacer.record(pace, SLOW, 1);
        }
        assert_eq!(width, NARROWEST);
        assert_eq!(pacer.next(WIDEST, speaking()).width, NARROWEST);
    }

    #[test]
    fn it_grows_back_after_a_quiet_period_and_not_before() {
        let mut pacer = Pacer::default();
        pacer.record(pacer.next(WIDEST, full()), SLOW, 1);
        let narrow = pacer.next(WIDEST, full()).width;
        assert!(narrow < WIDEST);
        // Two seconds of quiet frames at 30 a second: still as narrow.
        for _ in 0..60 {
            pacer.record(pacer.next(WIDEST, full()), FAST, 1);
        }
        assert_eq!(pacer.next(WIDEST, full()).width, narrow);
        // Past three seconds it grows, by a third each quiet period, never past the widest.
        for _ in 0..40 {
            pacer.record(pacer.next(WIDEST, full()), FAST, 1);
        }
        assert!(pacer.next(WIDEST, full()).width > narrow);
        for _ in 0..2000 {
            pacer.record(pacer.next(WIDEST, full()), FAST, 1);
        }
        assert_eq!(pacer.next(WIDEST, full()).width, WIDEST);
    }

    #[test]
    fn a_picture_that_stands_for_two_steps_counts_two_steps_of_quiet() {
        let mut pacer = Pacer::default();
        pacer.record(pacer.next(WIDEST, full()), SLOW, 1);
        let narrow = pacer.next(WIDEST, full()).width;
        // A face that thinks is drawn every other step: 40 pictures are 80 steps, 2.7 s at 30 a second.
        for _ in 0..40 {
            pacer.record(pacer.next(WIDEST, full()), FAST, 2);
        }
        assert_eq!(pacer.next(WIDEST, full()).width, narrow);
        // 3 s of steps are 45 pictures: it grows after the same three seconds as with every step.
        for _ in 0..10 {
            pacer.record(pacer.next(WIDEST, full()), FAST, 2);
        }
        assert!(pacer.next(WIDEST, full()).width > narrow);
    }

    #[test]
    fn a_frame_in_between_restarts_the_quiet_period() {
        let mut pacer = Pacer::default();
        pacer.record(pacer.next(WIDEST, full()), SLOW, 1);
        let narrow = pacer.next(WIDEST, full()).width;
        for round in 0..3 {
            for _ in 0..80 {
                pacer.record(pacer.next(WIDEST, full()), FAST, 1);
            }
            // Half the interval: neither quiet nor an overrun.
            pacer.record(pacer.next(WIDEST, full()), Duration::from_millis(15), 1);
            assert_eq!(pacer.next(WIDEST, full()).width, narrow, "round {round}");
        }
    }
}
