//! The program that builds an avatar's package (ADR 0166, slice 9b): the `soyeht` command line in
//! the shipped engine, and a stand-in in a test (`Hooks::avatar_builder`).

use soyeht_protocol::AvatarPackageFile;
use std::{
    path::{Path, PathBuf},
    sync::OnceLock,
    time::Instant,
};

/// What a build is run on: the avatar's source picture, the folder of frames and where the package
/// is made, with the file the build writes its steps to.
pub struct BuildJob {
    pub data: PathBuf,
    pub source: PathBuf,
    pub frames: PathBuf,
    pub out: PathBuf,
    pub progress_file: PathBuf,
    /// When the whole job has to be over (`retry::JOB_DEADLINE` after it started, from what each part may take): a program that
    /// would run past it is ended there.
    pub ends_at: Instant,
}

/// What the frames of an avatar are made from: its source picture, the image provider that edits it
/// (and the address and the model the person gave, if any) and the folder they are written to, one PNG
/// named `<id>.png` for each frame of the package.
pub struct FramesJob {
    /// What the seed of each edit is made from, with the frame and the attempt: the idempotency key
    /// of the request, so a rerun makes the same pictures.
    pub seed_key: String,
    pub data: PathBuf,
    pub source: PathBuf,
    pub out: PathBuf,
    pub provider: String,
    pub endpoint: Option<String>,
    pub model: Option<String>,
    /// When the whole job has to be over, as `BuildJob::ends_at`.
    pub ends_at: Instant,
    /// Whether the provider takes a seed, read once for the job.
    pub takes_seed: OnceLock<bool>,
}

/// One step of a build.
pub struct Step {
    pub stage: String,
    pub done: u32,
    pub total: u32,
}

/// The program that builds the package. It makes the package in `job.out` and answers with what it
/// made, or fails with a stable kind. `step` is called for each step it reports, from a thread of
/// the job and never under the Core lock.
pub trait AvatarBuilder: Send + Sync {
    fn build(&self, job: &BuildJob, step: &(dyn Fn(Step) + Sync)) -> Built;

    /// Makes the frames in `job.out`, one edit of the source picture for each, calling `step` for each
    /// picture made (`stage` `generate`, `done` of `total`); fails with a stable kind.
    fn make_frames(&self, job: &FramesJob, step: &(dyn Fn(Step) + Sync)) -> Framed;

    /// Makes the picture of one frame again, for the `attempt`th time (the first made it), with the
    /// seed that attempt gets; fails with a stable kind.
    fn remake_frame(&self, job: &FramesJob, frame: &str, attempt: u32) -> Installed;

    /// The ONNX Runtime and the face models, with whether each is installed in `data`.
    fn models(&self, data: &Path) -> ModelsRead;

    /// Installs what is not installed in `data`, writing its steps to `progress_file` and calling
    /// `step` for each, as `build` does; answers with what is installed when it ends, or fails with a
    /// stable kind.
    fn install_models(
        &self,
        data: &Path,
        progress_file: &Path,
        step: &(dyn Fn(Step) + Sync),
    ) -> ModelsRead;
}

/// What the models are, or the stable kind of why they could not be read.
pub type ModelsRead = std::result::Result<Vec<ModelState>, &'static str>;

/// An install that worked, or the stable kind of why it did not.
pub type Installed = std::result::Result<(), &'static str>;

/// One thing a build needs on this computer, as the program says it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelState {
    pub id: String,
    pub bytes: Option<u64>,
    pub installed: bool,
    /// Why it cannot be installed here, a stable kind.
    pub reason: Option<String>,
}

/// Why a build failed: a stable kind and, when the failure is about one frame, which one (what the
/// engine may make again when a new picture can fix it).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuildError {
    pub kind: &'static str,
    pub frame: Option<String>,
}

impl From<&'static str> for BuildError {
    fn from(kind: &'static str) -> Self {
        Self { kind, frame: None }
    }
}

/// What a build answers: the report, or why it failed.
pub type Built = std::result::Result<BuildReport, BuildError>;

/// The ids of the frames that were made, or the stable kind of why they were not.
pub type Framed = std::result::Result<Vec<String>, &'static str>;

/// What the program says it made: the hash of the package and every file of it.
pub struct BuildReport {
    pub hash: String,
    pub files: Vec<AvatarPackageFile>,
}
