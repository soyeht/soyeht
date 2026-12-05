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
use ort::{session::Session, value::Tensor};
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

fn session(bytes: &[u8]) -> Result<Session> {
    let builder = runtime(Session::builder(), "no session builder")?;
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

impl FaceModel {
    /// Loads the installed models (each checked against its pinned checksum).
    pub fn open(data: &Path) -> Result<Self> {
        let detector = session(&models::read(data, DETECTOR)?)?;
        let landmarker = session(&models::read(data, LANDMARKER)?)?;
        let anchors = anchors();
        debug_assert_eq!(anchors.len(), ANCHORS);
        Ok(Self {
            detector,
            landmarker,
            anchors,
        })
    }

    /// The region of the face in the picture, or `None` when the detector finds none.
    pub fn find(&mut self, picture: &Picture) -> Result<Option<Region>> {
        if picture.width.min(picture.height) < SMALLEST_SIDE {
            return Err(Error::Picture("smaller than 256 pixels"));
        }
        let (w, h) = (f64::from(picture.width), f64::from(picture.height));
        let fit = DETECTOR_SIDE as f64 / w.max(h);
        let (nw, nh) = (
            ((w * fit).round() as u32).max(1),
            ((h * fit).round() as u32).max(1),
        );
        let small = picture.shrink(nw, nh);
        let (ox, oy) = (
            (DETECTOR_SIDE as u32 - nw) / 2,
            (DETECTOR_SIDE as u32 - nh) / 2,
        );
        let mut input = vec![0.0f32; DETECTOR_SIDE * DETECTOR_SIDE * 3];
        for y in 0..nh {
            for x in 0..nw {
                let at = ((oy + y) as usize * DETECTOR_SIDE + (ox + x) as usize) * 3;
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
            self.detector.run(ort::inputs!["input" => tensor]),
            "the detector did not run",
        )?;
        let (Some(regressors), Some(scores)) =
            (outputs.get("regressors"), outputs.get("classificators"))
        else {
            return Err(Error::Runtime("the detector has other outputs"));
        };
        let (_, regressors) = runtime(regressors.try_extract_tensor::<f32>(), "regressors")?;
        let (_, scores) = runtime(scores.try_extract_tensor::<f32>(), "classificators")?;
        if regressors.len() != ANCHORS * 16 || scores.len() != ANCHORS {
            return Err(Error::Runtime("the detector has another shape"));
        }
        let best = scores
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.total_cmp(b.1))
            .map(|(i, v)| (i, *v));
        let Some((i, logit)) = best else {
            return Ok(None);
        };
        if sigmoid(logit) < MIN_SCORE {
            return Ok(None);
        }
        let (anchor, raw) = (self.anchors[i], &regressors[i * 16..(i + 1) * 16]);
        let side = DETECTOR_SIDE as f32;
        // Box centre and size, then the two eyes (keypoints 0 and 1), in the detector's input;
        // taking the border away puts them back in the picture.
        let (cx, cy) = (raw[0] / side + anchor[0], raw[1] / side + anchor[1]);
        let (bw, bh) = (raw[2] / side, raw[3] / side);
        let unpad = |x: f32, y: f32| -> [f64; 2] {
            [
                (f64::from(x) * DETECTOR_SIDE as f64 - f64::from(ox)) / f64::from(nw) * w,
                (f64::from(y) * DETECTOR_SIDE as f64 - f64::from(oy)) / f64::from(nh) * h,
            ]
        };
        let key = |k: usize| {
            unpad(
                raw[4 + 2 * k] / side + anchor[0],
                raw[5 + 2 * k] / side + anchor[1],
            )
        };
        let (first, second) = (key(0), key(1));
        let rotation = -f64::atan2(-(second[1] - first[1]), second[0] - first[0]);
        let rotation = rotation.sin().atan2(rotation.cos());
        let box_side = (f64::from(bw) * DETECTOR_SIDE as f64 / f64::from(nw) * w)
            .max(f64::from(bh) * DETECTOR_SIDE as f64 / f64::from(nh) * h);
        Ok(Some(Region {
            centre: unpad(cx, cy),
            side: box_side * ROI_SCALE,
            rotation,
        }))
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
            self.landmarker.run(ort::inputs!["input_12" => tensor]),
            "the landmark model did not run",
        )?;
        let (Some(points), Some(presence)) = (outputs.get("Identity"), outputs.get("Identity_1"))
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
        let points = points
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
            .collect();
        Ok(Some(Landmarks { points }))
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
}
