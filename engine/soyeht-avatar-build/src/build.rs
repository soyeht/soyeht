//! The build: a picture of a face and the frames made from it become an avatar package.
//!
//! 1. the source picture is read, made smaller if it is larger than a package may carry, and its
//!    landmarks are found;
//! 2. the places of this face (the mouth, the eyes, where the head turns) come from them;
//! 3. every frame an image model made is put over the source so that only its own part changes
//!    (`composite`);
//! 4. the landmarks of the eight mouth drawings give the mouth model (`mouth_mesh`);
//! 5. the package is assembled, written and checked with the loader every client uses.
//!
//! The build is CPU work of seconds. It calls `progress` after each step, with the number of steps
//! done and the number there are, so a screen can show a bar.

use crate::assemble::{Built, FrameReport, Parts, assemble};
use crate::composite::{Part, composite};
use crate::detect::FaceModel;
use crate::error::{Error, Result};
use crate::geometry::{Geometry, SMALLEST_MOUTH};
use crate::landmarks::Landmarks;
use crate::mouth_mesh::Lips;
use crate::picture::Picture;
use soyeht_avatar::{EYE_IDS, Shape};
use std::path::Path;

/// The largest side of the package's picture. Larger sources are made smaller, and so are their frames.
pub const CANVAS_SIDE: u32 = 1024;

/// What a step of the build says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Progress {
    /// A stable name of the kind of step: `source`, `frame`, `landmarks`, `mesh`, `package`.
    pub stage: &'static str,
    pub done: u32,
    pub total: u32,
}

/// Finds the landmarks of a picture. The build asks first for the source picture, and the finder
/// keeps where the face was: the frames are the same picture.
pub trait Landmarker {
    fn landmarks(&mut self, picture: &Picture) -> Result<Option<Landmarks>>;
}

/// The finder that uses the installed models.
pub struct ModelLandmarker {
    model: FaceModel,
    region: Option<crate::detect::Region>,
}

impl ModelLandmarker {
    pub fn new(model: FaceModel) -> Self {
        Self {
            model,
            region: None,
        }
    }
}

impl Landmarker for ModelLandmarker {
    fn landmarks(&mut self, picture: &Picture) -> Result<Option<Landmarks>> {
        let region = match self.region {
            Some(region) => region,
            None => {
                let Some(region) = self.model.find(picture)? else {
                    return Ok(None);
                };
                self.region = Some(region);
                region
            }
        };
        self.model.landmarks(picture, region)
    }
}

/// Whether a face is found in a picture, with the installed models: the check of one frame an
/// agent made, before the build.
pub fn face_found(data: &Path, picture: &[u8]) -> Result<bool> {
    let picture = Picture::decode(picture)?;
    let mut finder = ModelLandmarker::new(FaceModel::open(data)?);
    Ok(finder.landmarks(&picture)?.is_some())
}

/// The pictures of a build: the source, and a frame by its id.
pub struct Inputs<'a> {
    pub source: &'a [u8],
    pub frame: &'a mut dyn FnMut(&str) -> Result<Vec<u8>>,
}

/// The steps a build takes: the source, 16 frames, 9 landmark sets, the mesh and the package.
const STEPS: u32 = 1 + 16 + 9 + 1 + 1;

fn read(inputs: &mut Inputs<'_>, id: &str, side: Option<(u32, u32)>) -> Result<Picture> {
    let picture = Picture::decode(&(inputs.frame)(id)?)?;
    match side {
        Some((w, h)) if (picture.width, picture.height) != (w, h) => {
            Err(Error::FrameSize(id.to_owned()))
        }
        _ => Ok(picture),
    }
}

/// The package for a face. `landmarker` is asked for the landmarks of the source picture and then
/// of each composited mouth drawing.
pub fn build(
    landmarker: &mut dyn Landmarker,
    mut inputs: Inputs<'_>,
    mut progress: impl FnMut(Progress),
) -> Result<Built> {
    let mut done = 0u32;
    let mut step = |stage: &'static str| {
        done += 1;
        progress(Progress {
            stage,
            done,
            total: STEPS,
        });
    };
    let original = Picture::decode(inputs.source)?;
    let size = (original.width, original.height);
    let shrink = |picture: Picture| -> Picture {
        let longest = picture.width.max(picture.height);
        if longest <= CANVAS_SIDE {
            return picture;
        }
        let f = f64::from(CANVAS_SIDE) / f64::from(longest);
        picture.shrink(
            ((f64::from(picture.width) * f).round() as u32).max(1),
            ((f64::from(picture.height) * f).round() as u32).max(1),
        )
    };
    let source = shrink(original);
    let source_landmarks = landmarker
        .landmarks(&source)?
        .ok_or_else(|| Error::NoFace(crate::error::SOURCE_PICTURE.to_owned()))?;
    let geometry = Geometry::of(&source_landmarks);
    if geometry.mouth_width < SMALLEST_MOUTH {
        return Err(Error::FaceTooSmall);
    }
    // Decided before any frame is read: a face too large, and a mouth too near an edge.
    geometry.mouth_box_fits()?;
    geometry.mouth_box_inside(source.width, source.height)?;
    step("source");
    let mut composed = |ids: &[&'static str],
                        part: Part|
     -> Result<Vec<(&'static str, crate::composite::Composited)>> {
        ids.iter()
            .map(|id| {
                let frame = shrink(read(&mut inputs, id, Some(size))?);
                let done = composite(&source, &frame, &geometry, part);
                step("frame");
                Ok((*id, done))
            })
            .collect()
    };
    // The mouth frames are the drawings after `rest`, which is the source itself.
    let mouth_ids: Vec<&'static str> = Shape::ALL.iter().skip(1).map(|s| s.id()).collect();
    let mouth = composed(&mouth_ids, Part::Mouth)?;
    let eyes = composed(&EYE_IDS, Part::Eyes)?;
    let mut lips = vec![Lips::of(&source_landmarks)];
    step("landmarks");
    for (id, frame) in &mouth {
        let found = landmarker
            .landmarks(&frame.picture)?
            .ok_or_else(|| Error::NoFace((*id).to_owned()))?;
        lips.push(Lips::of(&found));
        step("landmarks");
    }
    let drawings: Vec<(&Picture, Lips)> = std::iter::once(&source)
        .chain(mouth.iter().map(|(_, c)| &c.picture))
        .zip(lips)
        .collect();
    step("mesh");
    let frames = mouth
        .iter()
        .chain(&eyes)
        .map(|(id, c)| FrameReport {
            id: (*id).to_owned(),
            shift: [round2(c.shift[0]), round2(c.shift[1])],
            changed_pixels: c.changed,
        })
        .collect();
    let built = assemble(&Parts {
        source: &source,
        geometry: &geometry,
        mouth: drawings,
        eyes: eyes.iter().map(|(id, c)| (*id, c)).collect(),
        frames,
    })?;
    step("package");
    Ok(built)
}

fn round2(value: f64) -> f64 {
    (value * 100.0).round() / 100.0
}
