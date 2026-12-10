#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]
//! The build of an avatar: one picture of a face and the frames an image model made from it
//! become the package the renderers draw (ADR 0166, slice 9b, `docs/avatar-build.md`).
//!
//! - `models`: the two face models, pinned and installed on request.
//! - `detect`: the face and its 478 landmarks, through the ONNX runtime.
//! - `geometry`: where this face's mouth, eyes and head are, from the landmarks.
//! - `composite`: a frame put over the source so that only its own part changes.
//! - `mouth_mesh`: the nine drawings of the mouth as one mesh morphing between them.
//! - `assemble` and `build`: the package, written and checked with the loader clients use.
//!
//! The package format and its loader are `soyeht-avatar`'s; this crate only produces it.

mod assemble;
mod build;
mod composite;
mod detect;
mod error;
mod geometry;
mod landmarks;
pub mod models;
mod mouth_mesh;
mod picture;
pub mod runtime;

pub use assemble::{Built, DOCUMENT, FrameReport, check_out};
pub use build::{CANVAS_SIDE, Inputs, Landmarker, ModelLandmarker, Progress, build, face_found};
pub use detect::FaceModel;
pub use error::{Error, KINDS, Result};
pub use landmarks::{
    BROW_LEFT, BROW_RIGHT, EYE_LEFT, EYE_RIGHT, LIPS_IN, LIPS_OUT, Landmarks, OVAL, POINTS,
};
pub use picture::Picture;
