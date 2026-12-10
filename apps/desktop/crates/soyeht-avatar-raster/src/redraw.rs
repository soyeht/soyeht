//! Whether a frame the runtime stepped is drawn (docs/avatar-runtime.md, "Which frames are
//! drawn"; `contracts/vectors/avatar-redraw.json`, which the Apple clients pass as well).
//!
//! The runtime is stepped at the frame rate whatever this says: a blink, a glance or a word is
//! found at the step it begins on. Drawing is what costs (the warp of the whole picture, and the
//! window's copy of every picture), and most idle frames differ from the one before only by the
//! sway of the head and the breath, a fraction of a pixel in a second. So a frame is drawn when
//!
//! - there is none drawn yet;
//! - the eyes, the state or the mouth are not what the last picture drew (the mouth by more than
//!   `WEIGHT_TOLERANCE` in any weight, half a level of an 8-bit pixel: the resting mouth settles
//!   towards its drawing for seconds, and each of those frames would else be drawn);
//! - the avatar speaks or listens and anything moved (the mouth is what is looked at while it
//!   speaks, and the nods of listening are what is looked at then: no slower pace);
//! - the avatar is idle or thinking, only the pose moved, and `SLOW_AFTER` seconds have passed
//!   since the last picture (15 a second at a pace of 30 steps; 0.05 and not 1/15 so that a step
//!   that comes a little early or late does not turn 15 into 10), unless the state changed less
//!   than `SETTLE_AFTER_CHANGE` seconds ago: the head and the brows move fast to a new state. Only
//!   there is the pose the sway of the head and the breath, a fraction of a pixel in a second.
//!
//! A frame equal to the last one drawn is never drawn again.

use soyeht_avatar::{Frame, MorphWeights, State};

/// The least time between two pictures that differ only by the pose, in seconds.
pub(crate) const SLOW_AFTER: f64 = 0.05;
/// How long after a change of state every step that moved the pose is drawn, in seconds.
pub(crate) const SETTLE_AFTER_CHANGE: f64 = 0.6;
/// How far a morph weight may be from the drawn one before the mouth is drawn again.
pub(crate) const WEIGHT_TOLERANCE: f64 = 0.5 / 255.0;

/// The frame last drawn and the time since.
#[derive(Debug, Clone, Copy)]
pub struct Redraw {
    drawn: Option<Frame>,
    elapsed: f64,
    /// The time since the state of the picture last drawn was put there.
    since_change: f64,
}

impl Default for Redraw {
    fn default() -> Self {
        Self {
            drawn: None,
            elapsed: 0.0,
            since_change: f64::INFINITY,
        }
    }
}

impl Redraw {
    /// Whether `frame`, `step` seconds after the one before it, is drawn.
    pub fn needs_picture(&mut self, frame: &Frame, step: f64) -> bool {
        let step = if step.is_finite() { step.max(0.0) } else { 0.0 };
        self.elapsed += step;
        self.since_change += step;
        let Some(last) = self.drawn else {
            return self.draw(frame);
        };
        if frame.acting.state != last.acting.state {
            self.since_change = 0.0;
        }
        if frame.acting.eye != last.acting.eye
            || frame.acting.state != last.acting.state
            || !same_mouth(&frame.weights, &last.weights)
        {
            return self.draw(frame);
        }
        if frame.acting.pose == last.acting.pose {
            return false;
        }
        if matches!(frame.acting.state, State::Speaking | State::Listening)
            || self.since_change < SETTLE_AFTER_CHANGE
            || self.elapsed >= SLOW_AFTER
        {
            return self.draw(frame);
        }
        false
    }

    fn draw(&mut self, frame: &Frame) -> bool {
        self.drawn = Some(*frame);
        self.elapsed = 0.0;
        true
    }
}

/// Whether two mouths are the same to a pixel.
fn same_mouth(a: &MorphWeights, b: &MorphWeights) -> bool {
    a.visemes
        .iter()
        .zip(b.visemes)
        .all(|(x, y)| (x - y).abs() <= WEIGHT_TOLERANCE)
}
