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
//!
//! The job also checks, before the first picture is paid for, that the build can run here (the
//! models are installed), and it has one deadline for all of it, `JOB_DEADLINE`.

use super::{cli::BUILD_DEADLINE, frames::FRAME_DEADLINE, kind_named};
use crate::avatar_builder::{AvatarBuilder, BuildJob, BuildReport, FramesJob, Step};
use std::{
    collections::BTreeMap,
    path::Path,
    time::{Duration, Instant},
};

/// The most frames the frame spec may list: a longer list is not the frames. It bounds the pictures
/// a job pays for, and so its deadline.
pub(crate) const FRAMES_CEILING: usize = 24;

/// How long a whole job may take, from what each part may take: a picture of every frame and the
/// pictures made again, each within `FRAME_DEADLINE`, and the build, the first and after each remake,
/// each within `BUILD_DEADLINE`. A job that every part of which is within its own deadline is within
/// this one, so a slow provider that works does not fail the job; one that hangs is ended by the
/// deadline of its own picture. Each program also gets no more than the time the job has left.
pub(crate) const JOB_DEADLINE: Duration = Duration::from_secs(
    (FRAMES_CEILING as u64 + MAX_REMAKES as u64) * FRAME_DEADLINE.as_secs()
        + (1 + MAX_REMAKES as u64) * BUILD_DEADLINE.as_secs(),
);

/// The most pictures of one frame a job makes, the first included.
pub(crate) const MAX_ATTEMPTS: u32 = 3;
/// The most pictures made again in one job, whatever the frame.
pub(crate) const MAX_REMAKES: u32 = 6;
/// The kinds of a failure a new picture of its frame can fix.
const FIXABLE: [&str; 3] = ["frame_size", "no_face", "lips_outside"];
/// How a remake names its stage: the frame follows.
pub(crate) const REMAKE_STAGE: &str = "remake:";

/// Whether the build can run on this computer, which is asked before the first picture so that a
/// person is not made to wait for sixteen pictures and then told the models are not there: the
/// failure is the kind of what is missing (`model_missing`) or the reason it cannot be installed here
/// (`unsupported`).
fn can_build(builder: &dyn AvatarBuilder, data: &Path) -> std::result::Result<(), &'static str> {
    let models = builder.models(data)?;
    match models.iter().find(|model| !model.installed) {
        None => Ok(()),
        Some(missing) => Err(kind_named(
            missing.reason.as_deref().unwrap_or("model_missing"),
        )),
    }
}

/// `Err(timed_out)` when the job's own time is over.
fn in_time(ends_at: Instant) -> std::result::Result<(), &'static str> {
    if Instant::now() >= ends_at {
        return Err("timed_out");
    }
    Ok(())
}

/// The frames are made first when the job asked for them, and the package is built from them,
/// again after a remake. `clear` removes the package of an earlier build, once the models are found
/// to be there. A job with no frames to make builds once.
pub(in crate::avatars) fn produce(
    builder: &dyn AvatarBuilder,
    job: &BuildJob,
    made: Option<&FramesJob>,
    step: &(dyn Fn(Step) + Sync),
    clear: &dyn Fn(),
) -> std::result::Result<BuildReport, &'static str> {
    // The package of an earlier build is the person's until the engine knows this job can run: a
    // job that is refused for what is missing leaves it, and `clear` takes it away once it cannot be.
    can_build(builder, &job.data)?;
    clear();
    let Some(frames) = made else {
        return builder.build(job, step).map_err(|error| error.kind);
    };
    in_time(frames.ends_at)?;
    let ids = builder.make_frames(frames, step)?;
    let mut attempts: BTreeMap<String, u32> = BTreeMap::new();
    let mut remakes = 0;
    loop {
        in_time(job.ends_at)?;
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
        in_time(frames.ends_at)?;
        builder.remake_frame(frames, frame, *attempt)?;
    }
}
