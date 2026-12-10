//! Making the frames of an avatar and building from them, making again a frame the build refuses
//! when a new picture can fix it (contract 19 section 10).
//!
//! A model that redraws a face sometimes draws a mouth the build cannot use (opened wider than the
//! mesh holds, no face found, a picture of another size). That is one frame, and another picture of
//! it often works, so the engine makes it again with another seed and builds again, as the person
//! would by hand. It is bounded: at most `MAX_ATTEMPTS` pictures of each frame (the first made it),
//! and at most `MAX_REMAKES` made again in one job, after which the build fails with its kind. Each
//! remake is a progress step (`remake:<frame>`, the attempt of `MAX_ATTEMPTS`), and its seed is made
//! from the request's key, the frame and the attempt, so a rerun makes the same pictures.

use crate::avatar_builder::{AvatarBuilder, BuildJob, BuildReport, FramesJob, Step};
use std::collections::BTreeMap;

/// The most pictures of one frame a job makes, the first included.
pub(crate) const MAX_ATTEMPTS: u32 = 3;
/// The most pictures made again in one job, whatever the frame.
pub(crate) const MAX_REMAKES: u32 = 6;
/// The kinds of a failure a new picture of its frame can fix.
const FIXABLE: [&str; 3] = ["frame_size", "no_face", "lips_outside"];
/// How a remake names its stage: the frame follows.
pub(crate) const REMAKE_STAGE: &str = "remake:";

/// The frames are made first when the job asked for them, and the package is built from them,
/// again after a remake. A job with no frames to make builds once.
pub(super) fn produce(
    builder: &dyn AvatarBuilder,
    job: &BuildJob,
    made: Option<&FramesJob>,
    step: &(dyn Fn(Step) + Sync),
) -> std::result::Result<BuildReport, &'static str> {
    let Some(frames) = made else {
        return builder.build(job, step).map_err(|error| error.kind);
    };
    let ids = builder.make_frames(frames, step)?;
    let mut attempts: BTreeMap<String, u32> = BTreeMap::new();
    let mut remakes = 0;
    loop {
        let error = match builder.build(job, step) {
            Ok(report) => return Ok(report),
            Err(error) => error,
        };
        // Only a frame this job made, that a new picture can fix, and within the bounds.
        let frame = error
            .frame
            .as_deref()
            .filter(|frame| ids.iter().any(|id| id == frame) && FIXABLE.contains(&error.kind));
        let Some(frame) = frame else {
            return Err(error.kind);
        };
        let attempt = attempts.entry(frame.to_owned()).or_insert(1);
        if *attempt >= MAX_ATTEMPTS || remakes >= MAX_REMAKES {
            return Err(error.kind);
        }
        *attempt += 1;
        remakes += 1;
        step(Step {
            stage: format!("{REMAKE_STAGE}{frame}"),
            done: *attempt,
            total: MAX_ATTEMPTS,
        });
        builder.remake_frame(frames, frame, *attempt)?;
    }
}
