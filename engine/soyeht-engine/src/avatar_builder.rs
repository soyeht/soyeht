//! The program that builds an avatar's package (ADR 0166, slice 9b): the `soyeht` command line in
//! the shipped engine, and a stand-in in a test (`Hooks::avatar_builder`).

use soyeht_protocol::AvatarPackageFile;
use std::path::{Path, PathBuf};

/// What a build is run on: the avatar's source picture, the folder of frames and where the package
/// is made, with the file the build writes its steps to.
pub struct BuildJob {
    pub data: PathBuf,
    pub source: PathBuf,
    pub frames: PathBuf,
    pub out: PathBuf,
    pub progress_file: PathBuf,
}

/// What the frames of an avatar are made from: its source picture, the image provider that edits it
/// (and the address and the model the person gave, if any) and the folder they are written to, one PNG
/// named `<id>.png` for each frame of the package.
pub struct FramesJob {
    pub data: PathBuf,
    pub source: PathBuf,
    pub out: PathBuf,
    pub provider: String,
    pub endpoint: Option<String>,
    pub model: Option<String>,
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
    fn make_frames(&self, job: &FramesJob, step: &(dyn Fn(Step) + Sync)) -> Installed;

    /// The ONNX Runtime and the face models, with whether each is installed in `data`.
    fn models(&self, data: &Path) -> ModelsRead;

    /// Installs what is not installed in `data`, writing its steps to `progress_file` and calling
    /// `step` for each, as `build` does; fails with a stable kind.
    fn install_models(
        &self,
        data: &Path,
        progress_file: &Path,
        step: &(dyn Fn(Step) + Sync),
    ) -> Installed;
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

/// What a build answers: the report, or the stable kind it failed with.
pub type Built = std::result::Result<BuildReport, &'static str>;

/// What the program says it made: the hash of the package and every file of it.
pub struct BuildReport {
    pub hash: String,
    pub files: Vec<AvatarPackageFile>,
}
