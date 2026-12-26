//! When the avatar's stage steps, draws and wakes itself (`docs/avatar-runtime.md`, "When a face
//! moves"). The rule is `Tempo::of`, whose cases are `contracts/vectors/avatar-pace.json`, which
//! the Apple clients pass too; its numbers are `x-clientPolicy.avatar`. `Stepper` turns the rule
//! into what a stage does each time it is painted, and the two frames below are the pictures a
//! stage draws without having moved to them.

use soyeht_avatar::{Audio, Eye, Frame, Gaze, Lid, MorphWeights, Params, Runtime, State};
use soyeht_protocol::client_policy::{
    AVATAR_IDLE_STEPS_PER_SECOND, AVATAR_SETTLE_MS, AVATAR_SPEAKING_STEPS_PER_SECOND,
    AVATAR_STEPS_PER_SECOND,
};
use std::time::{Duration, Instant};

/// A stage that has not been painted for this long is hidden.
const HIDDEN_AFTER: Duration = Duration::from_millis(500);
/// A step is never longer than this, however long the stage was away (seconds): the acting layer
/// is not told that a minute went by in one step.
const LONGEST_STEP: f64 = 0.1;

/// What is known of the person's sight of a stage.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sight {
    /// Somebody can see the stage.
    pub on_screen: bool,
    /// The app is the one the person works in.
    pub app_active: bool,
}

/// How a face moves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tempo {
    /// Nobody sees it: no frame and no timer.
    None,
    /// One picture, then nothing until something changes.
    Still,
    /// The slow life of a face that waits, and of one that thinks behind another app.
    Idle,
    /// A face that listens or thinks, and one that has just begun to wait.
    Attentive,
    Speaking,
}

impl Tempo {
    /// The rule. `since_change` is the seconds since the state changed where the person saw it.
    pub fn of(
        state: State,
        sight: Sight,
        reduced_motion: bool,
        held: bool,
        since_change: f64,
    ) -> Self {
        if !sight.on_screen {
            return Self::None;
        }
        if reduced_motion || held {
            return Self::Still;
        }
        match state {
            State::Speaking => Self::Speaking,
            State::Listening => Self::Attentive,
            State::Thinking if sight.app_active => Self::Attentive,
            State::Thinking => Self::Idle,
            // The head goes to its place and the mouth closes and comes to rest before it slows.
            State::Idle if since_change < AVATAR_SETTLE_MS as f64 / 1000.0 => Self::Attentive,
            State::Idle if sight.app_active => Self::Idle,
            State::Idle => Self::Still,
        }
    }

    /// The time between two steps, or `None` when nothing is stepped.
    pub fn interval(self) -> Option<Duration> {
        let a_second = match self {
            Self::None | Self::Still => return None,
            Self::Idle => AVATAR_IDLE_STEPS_PER_SECOND,
            Self::Attentive => AVATAR_STEPS_PER_SECOND,
            Self::Speaking => AVATAR_SPEAKING_STEPS_PER_SECOND,
        };
        Some(Duration::from_micros(1_000_000 / a_second))
    }
}

/// What a painted stage knows.
#[derive(Debug, Clone, Copy)]
pub struct Moment {
    pub now: Instant,
    /// The conversation's state; speaking when audio plays.
    pub state: State,
    /// The window of the stage is the one that receives the keys.
    pub app_active: bool,
    /// The system asks for reduced motion.
    pub reduced_motion: bool,
    /// The seconds into the sentence that plays, 0 when none does.
    pub heard: f64,
    /// The pixels the view shows the picture across.
    pub width: u32,
}

/// What the stage does now.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Turn {
    /// Nothing is due yet: wake after this long.
    Wait(Duration),
    /// Step the runtime by `step` seconds, draw what `Redraw` asks, and wake after `interval`.
    Step { step: f64, interval: Duration },
    /// Nobody saw the stage since its last step: draw `current_frame`, then wake after
    /// `interval`.
    CatchUp { interval: Duration },
    /// Draw `still_frame` and keep no timer; `resting`: of the face where it is.
    Still { resting: bool },
    /// The picture that stays is on screen: nothing to do, and no timer.
    Rests,
}

/// What a stage remembers between two paints.
#[derive(Debug, Clone, Copy, Default)]
pub struct Stepper {
    state: Option<State>,
    /// When the state changed where the person saw it.
    changed: Option<Instant>,
    stepped: Option<Instant>,
    due: Option<Instant>,
    painted: Option<Instant>,
    /// The state the picture that stays was made for, and the pixels it is shown across.
    still: Option<(State, u32)>,
}

impl Stepper {
    /// Whether the stage was painted a moment ago: a timer of one that was not wakes nothing.
    pub fn painted_lately(&self, now: Instant) -> bool {
        self.painted
            .is_some_and(|at| now.saturating_duration_since(at) < HIDDEN_AFTER)
    }

    /// What a stage painted at `moment` does.
    pub fn turn(&mut self, moment: Moment) -> Turn {
        let Moment {
            now,
            state,
            app_active,
            reduced_motion,
            heard,
            width,
        } = moment;
        // A face at rest has nothing to have moved through while nobody painted it, unless it is
        // seen again in the middle of a sentence.
        let unseen = !self.painted_lately(now)
            && (self.still.is_none() || heard >= HIDDEN_AFTER.as_secs_f64());
        self.painted = Some(now);
        if unseen {
            // A change nobody saw is not one to move through.
            (self.state, self.changed, self.due) = (Some(state), None, None);
        } else if self.state != Some(state) {
            // A change ends the wait between two steps.
            (self.state, self.changed, self.due) = (Some(state), Some(now), None);
        }
        let since_change = self.changed.map_or(f64::INFINITY, |at| {
            now.saturating_duration_since(at).as_secs_f64()
        });
        let sight = Sight {
            on_screen: true,
            app_active,
        };
        let tempo = Tempo::of(state, sight, reduced_motion, false, since_change);
        let Some(interval) = tempo.interval() else {
            let resting = match self.still {
                Some(made) if made == (state, width) => return Turn::Rests,
                // The same picture at another size: it is drawn again, and nothing is stepped.
                Some((made, _)) if made == state => true,
                Some(_) => false,
                None => !reduced_motion && !unseen && self.stepped.is_some(),
            };
            (self.still, self.stepped, self.due) = (Some((state, width)), None, None);
            return Turn::Still { resting };
        };
        if unseen {
            // The picture that stayed is no longer the one on screen.
            (self.stepped, self.due, self.still) = (Some(now), Some(now + interval), None);
            return Turn::CatchUp { interval };
        }
        if let Some(due) = self.due.filter(|due| now < *due) {
            return Turn::Wait(due - now);
        }
        let step = self.stepped.map_or(interval.as_secs_f64(), |last| {
            now.saturating_duration_since(last)
                .as_secs_f64()
                .min(LONGEST_STEP)
        });
        (self.stepped, self.due, self.still) = (Some(now), Some(now + interval), None);
        Turn::Step { step, interval }
    }
}

/// The face of a state with no motion in it (reduced motion, a face at rest): the runtime is
/// stepped to where it would be a second after the state began. A face that was moving up to now
/// gives the frame it stepped last, `resting`, and stays where it is. The picture may stay for
/// hours, so it is never of a blink, and a face that waits looks ahead with its mouth at rest.
pub fn still_frame(runtime: &mut Runtime, state: State, resting: Option<Frame>) -> Frame {
    let mut frame = match resting.filter(|frame| frame.acting.state == state) {
        Some(frame) => frame,
        None => {
            for _ in 1..10 {
                runtime.step(0.1, state, None);
            }
            runtime.step(0.1, state, None)
        }
    };
    frame.acting.eye.lid = Lid::Open;
    if state == State::Idle {
        frame.acting.eye = Eye {
            gaze: Gaze::Center,
            ..frame.acting.eye
        };
        frame.mouth = Params::REST;
        frame.weights = MorphWeights {
            visemes: Default::default(),
        };
    }
    frame
}

/// The frame of this moment for a stage nobody has seen since its last one: the runtime goes
/// through the last second of the audio at once, so that nothing on screen moves towards where it
/// should already be.
pub fn current_frame(runtime: &mut Runtime, state: State, audio: Option<Audio>) -> Frame {
    let steps = AVATAR_SPEAKING_STEPS_PER_SECOND;
    let step = 1.0 / steps as f64;
    let earlier = |left: u64| {
        audio.map(|heard| Audio {
            position: (heard.position - left as f64 * step).max(0.0),
            ..heard
        })
    };
    for left in (1..steps).rev() {
        runtime.step(step, state, earlier(left));
    }
    runtime.step(step, state, audio)
}
