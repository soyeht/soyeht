//! Finding the face and its 478 landmarks in a picture, with the two ONNX models through `ort`.
//! The method is the one of MediaPipe's Face Landmarker, which the models come from:
//!
//! 1. the picture, kept square by a border, is shrunk to 128 by 128 and the BlazeFace detector
//!    gives boxes and six keypoints on a fixed grid of 896 anchors;
//! 2. the best box becomes a square region of interest: 1.5 times its longer side, turned so that
//!    the line between the eyes is level;
//! 3. that region is cut out as 256 by 256 pixels and the landmark model gives 478 points in it,
//!    which are mapped back into the picture.
//!
//! A frame of the same face is not searched for again: the region found in the source picture is
//! used for every frame, so the landmarks of the frames are measured the same way.

use crate::error::{Error, Result};
use crate::landmarks::{Landmarks, POINTS};
use crate::models::{self, DETECTOR, LANDMARKER};
use crate::picture::Picture;
use ort::{environment::Environment, session::Session, value::Tensor};
use std::path::Path;

/// The side of the detector's input and of the landmark model's.
const DETECTOR_SIDE: usize = 128;
const LANDMARK_SIDE: usize = 256;
const ANCHORS: usize = 896;
/// The detector's score under which no face is taken (after the sigmoid).
const MIN_SCORE: f32 = 0.5;
/// The landmark model's own confidence that a face is in the crop, after the sigmoid.
const MIN_PRESENCE: f32 = 0.5;
/// How much larger than the detected box the region of interest is.
const ROI_SCALE: f64 = 1.5;
/// The smallest picture the detector can make anything of.
const SMALLEST_SIDE: u32 = 256;

/// A square region of the picture, turned by `rotation` about its centre.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Region {
    pub centre: [f64; 2],
    pub side: f64,
    /// Radians.
    pub rotation: f64,
}

pub struct FaceModel {
    detector: Session,
    landmarker: Session,
    anchors: Vec<[f32; 2]>,
}

fn runtime<T, E>(result: std::result::Result<T, E>, reason: &'static str) -> Result<T> {
    result.map_err(|_| Error::Runtime(reason))
}

fn session(environment: &Environment, bytes: &[u8]) -> Result<Session> {
    let builder = runtime(Session::builder(environment), "no session builder")?;
    let mut builder = runtime(builder.with_intra_threads(2), "threads")?;
    runtime(
        builder.commit_from_memory(bytes),
        "a model that cannot be loaded",
    )
}

/// The detector's anchors: the centres of its grid cells, two for each of the 16 by 16 cells of
/// the first layer and six for each of the 8 by 8 cells of the others (the layers of stride 16
/// share one grid). The anchors have no size of their own (`fixed_anchor_size`).
fn anchors() -> Vec<[f32; 2]> {
    let mut out = Vec::with_capacity(ANCHORS);
    for (cells, per_cell) in [(16usize, 2usize), (8, 6)] {
        for y in 0..cells {
            for x in 0..cells {
                let centre = [
                    (x as f32 + 0.5) / cells as f32,
                    (y as f32 + 0.5) / cells as f32,
                ];
                out.extend(std::iter::repeat_n(centre, per_cell));
            }
        }
    }
    out
}

/// The names of the tensors of the two networks, which the pinned files fix.
const DETECTOR_INPUT: &str = "input";
const DETECTOR_BOXES: &str = "regressors";
const DETECTOR_SCORES: &str = "classificators";
const LANDMARK_INPUT: &str = "input_12";
const LANDMARK_POINTS: &str = "Identity";
const LANDMARK_PRESENCE: &str = "Identity_1";

/// How the picture sits in the detector's square input: scaled by `fit` and centred by a border of
/// `offset` pixels each side (the detector's values are in that square).
#[derive(Debug, Clone, Copy, PartialEq)]
struct Letterbox {
    /// The picture's size in the square, in pixels.
    inner: [u32; 2],
    offset: [u32; 2],
    /// The picture's size in its own pixels.
    picture: [f64; 2],
}

impl Letterbox {
    fn of(width: u32, height: u32) -> Self {
        let fit = DETECTOR_SIDE as f64 / f64::from(width.max(height));
        let inner = [
            ((f64::from(width) * fit).round() as u32).max(1),
            ((f64::from(height) * fit).round() as u32).max(1),
        ];
        Self {
            inner,
            offset: [
                (DETECTOR_SIDE as u32 - inner[0]) / 2,
                (DETECTOR_SIDE as u32 - inner[1]) / 2,
            ],
            picture: [f64::from(width), f64::from(height)],
        }
    }

    /// A position of the detector's input (0 to 1 across the square) in the picture's pixels, the
    /// border taken away.
    fn unpad(&self, x: f32, y: f32) -> [f64; 2] {
        let side = DETECTOR_SIDE as f64;
        [
            (f64::from(x) * side - f64::from(self.offset[0])) / f64::from(self.inner[0])
                * self.picture[0],
            (f64::from(y) * side - f64::from(self.offset[1])) / f64::from(self.inner[1])
                * self.picture[1],
        ]
    }
}

/// The region of interest of the most confident detection, or `None` when none is sure enough.
/// `regressors` are the 16 values of each anchor (box centre and size, then six keypoints, as
/// offsets from the anchor in input pixels), `scores` the logits.
fn best_region(
    anchors: &[[f32; 2]],
    regressors: &[f32],
    scores: &[f32],
    letterbox: Letterbox,
) -> Option<Region> {
    let (i, logit) = scores
        .iter()
        .enumerate()
        .max_by(|a, b| a.1.total_cmp(b.1))
        .map(|(i, v)| (i, *v))?;
    if sigmoid(logit) < MIN_SCORE {
        return None;
    }
    let (anchor, raw) = (anchors[i], &regressors[i * 16..(i + 1) * 16]);
    let side = DETECTOR_SIDE as f32;
    let (cx, cy) = (raw[0] / side + anchor[0], raw[1] / side + anchor[1]);
    let key = |k: usize| {
        letterbox.unpad(
            raw[4 + 2 * k] / side + anchor[0],
            raw[5 + 2 * k] / side + anchor[1],
        )
    };
    // The two eyes (keypoints 0 and 1) turn the region so that the line between them is level.
    let (first, second) = (key(0), key(1));
    let rotation = -f64::atan2(-(second[1] - first[1]), second[0] - first[0]);
    let rotation = rotation.sin().atan2(rotation.cos());
    // The box's size is in input pixels; the border takes nothing from it.
    let across = f64::from(raw[2]) / f64::from(letterbox.inner[0]) * letterbox.picture[0];
    let down = f64::from(raw[3]) / f64::from(letterbox.inner[1]) * letterbox.picture[1];
    let box_side = across.max(down);
    Some(Region {
        centre: letterbox.unpad(cx, cy),
        side: box_side * ROI_SCALE,
        rotation,
    })
}

/// The points of the landmark model (`x, y, z` in the crop's pixels) in the picture, for the
/// region the crop was cut from.
fn project(points: &[f32], region: Region) -> Vec<[f64; 2]> {
    let (sin, cos) = region.rotation.sin_cos();
    points
        .as_chunks::<3>()
        .0
        .iter()
        .map(|p| {
            let (dx, dy) = (
                (f64::from(p[0]) / LANDMARK_SIDE as f64 - 0.5) * region.side,
                (f64::from(p[1]) / LANDMARK_SIDE as f64 - 0.5) * region.side,
            );
            [
                region.centre[0] + cos * dx - sin * dy,
                region.centre[1] + sin * dx + cos * dy,
            ]
        })
        .collect()
}

impl FaceModel {
    /// Loads the installed runtime and models (each checked against its pinned checksum). When
    /// several faces are in the picture the most confident one is used.
    pub fn open(data: &Path) -> Result<Self> {
        let environment = crate::runtime::load(data)?;
        let detector = session(&environment, &models::read(data, DETECTOR)?)?;
        let landmarker = session(&environment, &models::read(data, LANDMARKER)?)?;
        Ok(Self {
            detector,
            landmarker,
            anchors: anchors(),
        })
    }

    /// The region of the face in the picture, or `None` when the detector finds none.
    pub fn find(&mut self, picture: &Picture) -> Result<Option<Region>> {
        if picture.width.min(picture.height) < SMALLEST_SIDE {
            return Err(Error::Picture("smaller than 256 pixels"));
        }
        let letterbox = Letterbox::of(picture.width, picture.height);
        let small = picture.shrink(letterbox.inner[0], letterbox.inner[1]);
        let mut input = vec![0.0f32; DETECTOR_SIDE * DETECTOR_SIDE * 3];
        for y in 0..letterbox.inner[1] {
            for x in 0..letterbox.inner[0] {
                let at = ((letterbox.offset[1] + y) as usize * DETECTOR_SIDE
                    + (letterbox.offset[0] + x) as usize)
                    * 3;
                for (c, v) in small.pixel(x, y).iter().enumerate() {
                    input[at + c] = f32::from(*v) / 127.5 - 1.0;
                }
            }
        }
        let tensor = runtime(
            Tensor::from_array(([1usize, DETECTOR_SIDE, DETECTOR_SIDE, 3], input)),
            "an input that cannot be made",
        )?;
        let outputs = runtime(
            self.detector.run(ort::inputs![DETECTOR_INPUT => tensor]),
            "the detector did not run",
        )?;
        let (Some(regressors), Some(scores)) =
            (outputs.get(DETECTOR_BOXES), outputs.get(DETECTOR_SCORES))
        else {
            return Err(Error::Runtime("the detector has other outputs"));
        };
        let (_, regressors) = runtime(regressors.try_extract_tensor::<f32>(), "regressors")?;
        let (_, scores) = runtime(scores.try_extract_tensor::<f32>(), "classificators")?;
        if regressors.len() != ANCHORS * 16 || scores.len() != ANCHORS {
            return Err(Error::Runtime("the detector has another shape"));
        }
        Ok(best_region(&self.anchors, regressors, scores, letterbox))
    }

    /// The 478 landmarks of the face in `region` of the picture, or `None` when the model does not
    /// think a face is there.
    pub fn landmarks(&mut self, picture: &Picture, region: Region) -> Result<Option<Landmarks>> {
        let (sin, cos) = region.rotation.sin_cos();
        let step = region.side / LANDMARK_SIDE as f64;
        let mut input = Vec::with_capacity(LANDMARK_SIDE * LANDMARK_SIDE * 3);
        for v in 0..LANDMARK_SIDE {
            for u in 0..LANDMARK_SIDE {
                let (dx, dy) = (
                    (u as f64 + 0.5) * step - region.side / 2.0,
                    (v as f64 + 0.5) * step - region.side / 2.0,
                );
                // A position of the picture in pixels whose centre is at the half; the sampler's
                // integer positions are the centres.
                let x = region.centre[0] + cos * dx - sin * dy - 0.5;
                let y = region.centre[1] + sin * dx + cos * dy - 0.5;
                let inside = x >= -0.5
                    && y >= -0.5
                    && x <= f64::from(picture.width) - 0.5
                    && y <= f64::from(picture.height) - 0.5;
                let colour = if inside {
                    picture.sample(x, y)
                } else {
                    [0.0; 3]
                };
                input.extend(colour.map(|c| (c / 255.0) as f32));
            }
        }
        let tensor = runtime(
            Tensor::from_array(([1usize, LANDMARK_SIDE, LANDMARK_SIDE, 3], input)),
            "an input that cannot be made",
        )?;
        let outputs = runtime(
            self.landmarker.run(ort::inputs![LANDMARK_INPUT => tensor]),
            "the landmark model did not run",
        )?;
        let (Some(points), Some(presence)) =
            (outputs.get(LANDMARK_POINTS), outputs.get(LANDMARK_PRESENCE))
        else {
            return Err(Error::Runtime("the landmark model has other outputs"));
        };
        let (_, points) = runtime(points.try_extract_tensor::<f32>(), "points")?;
        let (_, presence) = runtime(presence.try_extract_tensor::<f32>(), "presence")?;
        if points.len() != POINTS * 3 || presence.is_empty() {
            return Err(Error::Runtime("the landmark model has another shape"));
        }
        if sigmoid(presence[0]) < MIN_PRESENCE {
            return Ok(None);
        }
        Ok(Some(Landmarks {
            points: project(points, region),
        }))
    }
}

fn sigmoid(x: f32) -> f32 {
    1.0 / (1.0 + (-x.clamp(-100.0, 100.0)).exp())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_detector_has_896_anchors_on_two_grids() {
        let list = anchors();
        assert_eq!(list.len(), ANCHORS);
        // The first cell of the 16 by 16 grid, twice, then its neighbour.
        assert_eq!(list[0], [0.5 / 16.0, 0.5 / 16.0]);
        assert_eq!(list[1], list[0]);
        assert_eq!(list[2], [1.5 / 16.0, 0.5 / 16.0]);
        // The first cell of the 8 by 8 grid, six times.
        let second = 16 * 16 * 2;
        assert_eq!(list[second], [0.5 / 8.0, 0.5 / 8.0]);
        assert_eq!(list[second + 5], list[second]);
        assert_eq!(list[second + 6], [1.5 / 8.0, 0.5 / 8.0]);
    }

    #[test]
    fn a_picture_that_is_not_square_sits_in_the_middle_of_the_detectors_input() {
        // 400 by 200 is 128 by 64 in the square, with 32 rows of border above and below.
        let letterbox = Letterbox::of(400, 200);
        assert_eq!(letterbox.inner, [128, 64]);
        assert_eq!(letterbox.offset, [0, 32]);
        // The middle of the square is the middle of the picture; the top of the picture is at a
        // quarter of the square.
        let middle = letterbox.unpad(0.5, 0.5);
        assert!((middle[0] - 200.0).abs() < 1e-9 && (middle[1] - 100.0).abs() < 1e-9);
        let top = letterbox.unpad(0.0, 0.25);
        assert!(top[0].abs() < 1e-9 && top[1].abs() < 1e-9, "{top:?}");
    }

    /// The regressors of a detection at anchor `at`: a box of 32 by 24 input pixels at the anchor,
    /// with the eyes `eye_gap` apart level, or the second eye `drop` lower.
    fn detection(at: usize, drop: f32) -> (Vec<f32>, Vec<f32>) {
        let mut regressors = vec![0.0f32; ANCHORS * 16];
        let mut scores = vec![-10.0f32; ANCHORS];
        scores[at] = 5.0;
        let raw = &mut regressors[at * 16..(at + 1) * 16];
        raw[2] = 32.0;
        raw[3] = 24.0;
        // Keypoints 0 and 1: the eyes, 20 pixels apart, the second one `drop` lower.
        raw[4] = -10.0;
        raw[6] = 10.0;
        raw[7] = drop;
        (regressors, scores)
    }

    #[test]
    fn the_best_detection_gives_a_square_region_one_and_a_half_times_the_longer_side() {
        let anchors = anchors();
        let at = 16 * 16 * 2 + 6 * 9; // a cell of the 8 by 8 grid
        let (regressors, scores) = detection(at, 0.0);
        let letterbox = Letterbox::of(640, 640);
        let region = best_region(&anchors, &regressors, &scores, letterbox).unwrap();
        // 32 input pixels of 128 across a 640 picture: 160 pixels, times 1.5.
        assert!((region.side - 240.0).abs() < 1e-6, "{}", region.side);
        let expected = letterbox.unpad(anchors[at][0], anchors[at][1]);
        assert!((region.centre[0] - expected[0]).abs() < 1e-6);
        // Eyes level: no turn.
        assert!(region.rotation.abs() < 1e-9);
        // The second eye lower than the first (the line between the eyes slopes down to the
        // right): the region turns by the angle that brings that line level.
        let (regressors, scores) = detection(at, 5.0);
        let turned = best_region(&anchors, &regressors, &scores, letterbox).unwrap();
        let expected = -f64::atan2(-(5.0 * 4.0), 20.0 * 4.0);
        assert!(
            (turned.rotation - expected).abs() < 1e-6,
            "{}",
            turned.rotation
        );
        assert!(turned.rotation > 0.0);
    }

    #[test]
    fn a_detector_that_is_not_sure_finds_no_face() {
        let anchors = anchors();
        let (regressors, mut scores) = detection(3, 0.0);
        scores[3] = -1.0;
        assert!(best_region(&anchors, &regressors, &scores, Letterbox::of(256, 256)).is_none());
    }

    #[test]
    fn the_landmark_model_s_points_go_back_into_the_picture_through_the_region() {
        // The middle of the crop is the middle of the region, and a point a quarter of the crop
        // right of the middle is a quarter of the side to the right, in the region's turned frame.
        let mut points = vec![0.0f32; 3 * 2];
        points[0] = 128.0;
        points[1] = 128.0;
        points[3] = 192.0;
        points[4] = 128.0;
        let level = Region {
            centre: [300.0, 200.0],
            side: 200.0,
            rotation: 0.0,
        };
        let projected = project(&points, level);
        assert_eq!(projected[0], [300.0, 200.0]);
        assert!((projected[1][0] - 350.0).abs() < 1e-9 && (projected[1][1] - 200.0).abs() < 1e-9);
        let quarter_turn = Region {
            rotation: std::f64::consts::FRAC_PI_2,
            ..level
        };
        let turned = project(&points, quarter_turn);
        assert!((turned[1][0] - 300.0).abs() < 1e-9 && (turned[1][1] - 250.0).abs() < 1e-9);
    }

    #[test]
    fn the_tensors_are_the_ones_the_pinned_models_name() {
        // Changing a name here means changing the pinned file: the models of `models.rs` are
        // the ones these names were read from.
        assert_eq!(
            [DETECTOR_INPUT, DETECTOR_BOXES, DETECTOR_SCORES],
            ["input", "regressors", "classificators"]
        );
        assert_eq!(
            [LANDMARK_INPUT, LANDMARK_POINTS, LANDMARK_PRESENCE],
            ["input_12", "Identity", "Identity_1"]
        );
    }
}
