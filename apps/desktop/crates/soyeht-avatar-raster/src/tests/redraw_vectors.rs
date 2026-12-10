//! `contracts/vectors/avatar-redraw.json`: when a frame the runtime stepped is drawn, which the
//! Apple clients pass too.

use super::raster_tests::{NEUTRAL, frame as idle_frame};
use crate::redraw::{Redraw, SETTLE_AFTER_CHANGE, SLOW_AFTER, WEIGHT_TOLERANCE};
use soyeht_avatar::{Eye, Frame, Gaze, Lid, MorphWeights, Pose, State};
use std::path::PathBuf;

fn frame(step: &serde_json::Value) -> Frame {
    let number = |key: &str| step[key].as_f64().unwrap();
    let text = |key: &str| step[key].as_str().unwrap();
    let mut visemes = [0.0; 8];
    visemes[1] = number("mouth");
    visemes[7] = number("mouthLdt");
    let gaze = match text("gaze") {
        "center" => Gaze::Center,
        "left" => Gaze::Left,
        "right" => Gaze::Right,
        "up" => Gaze::Up,
        "down" => Gaze::Down,
        other => {
            assert_eq!(other, "upleft");
            Gaze::UpLeft
        }
    };
    let lid = match text("lid") {
        "open" => Lid::Open,
        "half" => Lid::Half,
        other => {
            assert_eq!(other, "closed");
            Lid::Closed
        }
    };
    let state = match text("state") {
        "idle" => State::Idle,
        "listening" => State::Listening,
        "thinking" => State::Thinking,
        other => {
            assert_eq!(other, "speaking");
            State::Speaking
        }
    };
    let mut frame = idle_frame(
        MorphWeights { visemes },
        Eye {
            gaze,
            lid,
            soft: step["soft"].as_bool().unwrap(),
        },
        Pose {
            rot: number("rot"),
            breath: number("breath"),
            zoom: number("zoom"),
            ..NEUTRAL
        },
    );
    frame.acting.state = state;
    frame
}

#[test]
fn a_frame_is_drawn_when_the_shared_vector_says_so() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../../../contracts/vectors/avatar-redraw.json");
    let file: serde_json::Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    assert_eq!(file["slowAfter"].as_f64().unwrap(), SLOW_AFTER);
    assert_eq!(
        file["settleAfterChange"].as_f64().unwrap(),
        SETTLE_AFTER_CHANGE
    );
    assert!((file["weightTolerance"].as_f64().unwrap() - WEIGHT_TOLERANCE).abs() < 1e-12);
    let cases = file["cases"].as_array().unwrap();
    assert!(cases.len() >= 22);
    for case in cases {
        let mut redraw = Redraw::default();
        for (index, step) in case["steps"].as_array().unwrap().iter().enumerate() {
            let drawn = redraw.needs_picture(&frame(step), step["dt"].as_f64().unwrap());
            assert_eq!(
                drawn,
                step["draw"].as_bool().unwrap(),
                "{} / step {index}",
                case["name"]
            );
        }
    }
}
