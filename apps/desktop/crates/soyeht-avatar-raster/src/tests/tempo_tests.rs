//! `contracts/vectors/avatar-pace.json`, which the Apple clients pass too, and what a painted
//! stage does with the rule (`Stepper`).

use super::raster_tests::SPEC;
use crate::tempo::{Moment, Sight, Stepper, Tempo, Turn, current_frame, still_frame};
use soyeht_avatar::{Audio, Gaze, Lid, Params, Runtime, State, Tune};
use std::{
    path::PathBuf,
    time::{Duration, Instant},
};

const HIDDEN: Duration = Duration::from_secs(5);

fn state(name: &str) -> State {
    match name {
        "idle" => State::Idle,
        "listening" => State::Listening,
        "thinking" => State::Thinking,
        other => {
            assert_eq!(other, "speaking");
            State::Speaking
        }
    }
}

#[test]
fn a_face_moves_as_the_shared_vector_says() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../../../contracts/vectors/avatar-pace.json");
    let file: serde_json::Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    let cases = file["cases"].as_array().unwrap();
    assert!(cases.len() >= 20);
    for case in cases {
        let flag = |key: &str| case[key].as_bool().unwrap();
        let sight = Sight {
            on_screen: flag("onScreen"),
            app_active: flag("appActive"),
        };
        let tempo = Tempo::of(
            state(case["state"].as_str().unwrap()),
            sight,
            flag("reducedMotion"),
            flag("held"),
            case["sinceChange"].as_f64().unwrap_or(f64::INFINITY),
        );
        let expected = match case["pace"].as_str().unwrap() {
            "none" => Tempo::None,
            "still" => Tempo::Still,
            "idle" => Tempo::Idle,
            "attentive" => Tempo::Attentive,
            other => {
                assert_eq!(other, "speaking");
                Tempo::Speaking
            }
        };
        assert_eq!(tempo, expected, "{}", case["name"]);
    }
}

#[test]
fn the_intervals_are_the_policys_ten_thirty_and_sixty_a_second() {
    assert_eq!(Tempo::None.interval(), None);
    assert_eq!(Tempo::Still.interval(), None);
    assert_eq!(Tempo::Idle.interval(), Some(Duration::from_millis(100)));
    assert_eq!(
        Tempo::Attentive.interval(),
        Some(Duration::from_micros(33_333))
    );
    assert_eq!(
        Tempo::Speaking.interval(),
        Some(Duration::from_micros(16_666))
    );
}

/// A stage painted whenever it asks to be woken.
struct Painted {
    stepper: Stepper,
    now: Instant,
    state: State,
    app_active: bool,
    reduced_motion: bool,
    heard: f64,
    width: u32,
}

impl Painted {
    fn new(state: State, app_active: bool) -> Self {
        Self {
            stepper: Stepper::default(),
            now: Instant::now(),
            state,
            app_active,
            reduced_motion: false,
            heard: 0.0,
            width: 300,
        }
    }

    fn paint(&mut self) -> Turn {
        self.stepper.turn(Moment {
            now: self.now,
            state: self.state,
            app_active: self.app_active,
            reduced_motion: self.reduced_motion,
            heard: self.heard,
            width: self.width,
        })
    }

    fn after(&mut self, time: Duration) -> Turn {
        self.now += time;
        self.paint()
    }

    /// Paints for `time`, waking when the stage asks to; counts the steps and says whether the
    /// stage ended with a timer.
    fn run(&mut self, time: Duration) -> (usize, bool) {
        let end = self.now + time;
        let mut steps = 0;
        let mut turn = self.paint();
        loop {
            let delay = match turn {
                Turn::Step { interval, .. } | Turn::CatchUp { interval } => {
                    steps += 1;
                    interval
                }
                Turn::Wait(delay) => delay,
                Turn::Still { .. } | Turn::Rests => return (steps, false),
            };
            if self.now + delay > end {
                return (steps, true);
            }
            turn = self.after(delay);
        }
    }

    /// Steps a second, once the face has settled into its state.
    fn rate(state: State, app_active: bool) -> usize {
        let mut stage = Self::new(state, app_active);
        stage.run(Duration::from_secs(2));
        stage.run(Duration::from_secs(10)).0 / 10
    }
}

#[test]
fn a_waiting_face_of_the_active_window_is_stepped_ten_times_a_second() {
    assert_eq!(Painted::rate(State::Idle, true), 10);
}

#[test]
fn behind_another_window_speaking_and_listening_keep_their_pace_and_thinking_goes_slow() {
    assert_eq!(Painted::rate(State::Speaking, false), 60);
    assert_eq!(Painted::rate(State::Listening, false), 30);
    assert_eq!(Painted::rate(State::Thinking, false), 10);
    assert_eq!(Painted::rate(State::Thinking, true), 30);
}

#[test]
fn a_waiting_face_rests_with_no_timer_when_the_window_is_not_active() {
    let mut stage = Painted::new(State::Idle, true);
    assert!(stage.run(Duration::from_secs(2)).1);
    stage.app_active = false;
    // Where it is, at once; and then nothing, however long, however often the window repaints.
    assert_eq!(
        stage.after(Duration::from_millis(10)),
        Turn::Still { resting: true }
    );
    for _ in 0..3 {
        assert_eq!(stage.after(HIDDEN), Turn::Rests);
    }
    stage.app_active = true;
    assert!(matches!(stage.after(HIDDEN), Turn::Step { .. }));
}

#[test]
fn a_waiting_face_first_seen_behind_another_window_is_one_picture() {
    let mut stage = Painted::new(State::Idle, false);
    assert_eq!(stage.paint(), Turn::Still { resting: false });
    assert_eq!(stage.after(Duration::from_millis(10)), Turn::Rests);
}

#[test]
fn a_picture_at_rest_is_made_again_when_the_view_shows_it_at_another_size() {
    let mut stage = Painted::new(State::Idle, false);
    assert_eq!(stage.paint(), Turn::Still { resting: false });
    assert_eq!(stage.after(Duration::from_millis(10)), Turn::Rests);
    stage.width = 400;
    assert_eq!(
        stage.after(Duration::from_millis(10)),
        Turn::Still { resting: true }
    );
    assert_eq!(stage.after(Duration::from_millis(10)), Turn::Rests);
}

#[test]
fn a_face_at_rest_seen_again_in_the_middle_of_a_sentence_shows_that_moment() {
    let rested = || {
        let mut stage = Painted::new(State::Idle, false);
        stage.paint();
        stage.state = State::Speaking;
        stage
    };
    let mut stage = rested();
    stage.heard = 3.0;
    assert!(matches!(stage.after(HIDDEN), Turn::CatchUp { .. }));
    // What rested before is off the screen now: the next rest is drawn, also with no step between.
    (stage.state, stage.heard, stage.reduced_motion) = (State::Idle, 0.0, true);
    assert!(matches!(
        stage.after(Duration::from_millis(10)),
        Turn::Still { .. }
    ));
    // A sentence that has just begun is moved into from the rest the person sees.
    let mut stage = rested();
    stage.heard = 0.02;
    assert!(matches!(stage.after(HIDDEN), Turn::Step { .. }));
}

#[test]
fn a_change_of_state_ends_the_wait_between_two_steps() {
    let mut stage = Painted::new(State::Idle, true);
    stage.run(Duration::from_secs(2));
    assert!(matches!(
        stage.after(Duration::from_millis(100)),
        Turn::Step { .. }
    ));
    assert!(matches!(
        stage.after(Duration::from_millis(10)),
        Turn::Wait(_)
    ));
    stage.state = State::Speaking;
    assert!(matches!(
        stage.after(Duration::from_millis(1)),
        Turn::Step { .. }
    ));
}

#[test]
fn a_stage_nobody_painted_shows_the_moment_at_once_and_its_timer_wakes_nothing() {
    let mut stage = Painted::new(State::Speaking, true);
    stage.run(Duration::from_secs(1));
    assert!(
        stage
            .stepper
            .painted_lately(stage.now + Duration::from_millis(100))
    );
    assert!(!stage.stepper.painted_lately(stage.now + HIDDEN));
    assert!(matches!(stage.after(HIDDEN), Turn::CatchUp { .. }));
    // A change nobody saw is not one to settle through: it rests at once.
    stage.state = State::Idle;
    stage.app_active = false;
    assert_eq!(stage.after(HIDDEN), Turn::Still { resting: false });
}

#[test]
fn with_reduced_motion_a_face_is_one_picture_per_state_and_no_timer() {
    let mut stage = Painted::new(State::Idle, true);
    stage.reduced_motion = true;
    for state in [
        State::Idle,
        State::Listening,
        State::Thinking,
        State::Speaking,
    ] {
        stage.state = state;
        assert_eq!(stage.after(HIDDEN), Turn::Still { resting: false });
        assert_eq!(stage.after(Duration::from_millis(10)), Turn::Rests);
    }
}

fn runtime(seed: u64) -> Runtime {
    Runtime::new(&SPEC.package(), Tune::default(), seed)
}

#[test]
fn a_picture_that_stays_is_never_of_a_blink_and_a_waiting_face_looks_ahead() {
    for seed in 0..40 {
        let mut runtime = runtime(seed);
        for _ in 0..(20 + seed) {
            runtime.step(0.1, State::Idle, None);
        }
        let moving = runtime.step(0.1, State::Idle, None);
        // A face whose mouth is still open comes to rest with it closed.
        let heard = Audio {
            position: 0.1,
            db: Some(-10.0),
        };
        let open = runtime.step(0.1, State::Idle, Some(heard));
        assert_ne!(open.mouth, Params::REST, "seed {seed}");
        let shut = still_frame(&mut runtime, State::Idle, Some(open));
        assert_eq!(shut.mouth, Params::REST, "seed {seed}");
        assert_eq!(shut.weights.visemes, [0.0; 8], "seed {seed}");
        // A picture at rest made again, for another size of the view, is the same frame.
        assert_eq!(
            still_frame(&mut runtime, State::Idle, Some(shut)),
            shut,
            "seed {seed}"
        );
        // Where the face is, and a second further on.
        for resting in [Some(moving), None] {
            let frame = still_frame(&mut runtime, State::Idle, resting);
            assert_eq!(frame.acting.eye.lid, Lid::Open, "seed {seed}");
            assert_eq!(frame.acting.eye.gaze, Gaze::Center, "seed {seed}");
            assert_eq!(frame.mouth, Params::REST, "seed {seed}");
            assert_eq!(frame.weights.visemes, [0.0; 8], "seed {seed}");
            if resting.is_some() {
                assert_eq!(frame.acting.pose, moving.acting.pose, "seed {seed}");
            } else {
                assert_ne!(frame.acting.pose, moving.acting.pose, "seed {seed}");
            }
        }
    }
}

#[test]
fn a_face_seen_again_while_it_speaks_has_the_mouth_of_that_moment() {
    let heard = |position: f64| {
        Some(Audio {
            position,
            db: Some(-10.0),
        })
    };
    let mut long = runtime(3);
    let mut steady = long.step(1.0 / 60.0, State::Speaking, heard(0.0));
    for step in 1..600 {
        steady = long.step(1.0 / 60.0, State::Speaking, heard(f64::from(step) / 60.0));
    }
    let mut again = runtime(3);
    let first = current_frame(&mut again, State::Speaking, heard(599.0 / 60.0));
    let apart = first
        .weights
        .visemes
        .iter()
        .zip(steady.weights.visemes)
        .map(|(a, b)| (a - b).abs())
        .fold(0.0, f64::max);
    assert!(apart < 0.05, "{apart}");
}
