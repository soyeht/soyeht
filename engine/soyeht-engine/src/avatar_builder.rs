//! The program that builds an avatar's package (ADR 0166, slice 9b): the `soyeht` command line in
//! the shipped engine, and a stand-in in a test (`Hooks::avatar_builder`).

use soyeht_protocol::AvatarPackageFile;
use std::path::PathBuf;

/// What a build is run on: the avatar's source picture, the folder of frames and where the package
/// is made, with the file the build writes its steps to.
pub struct BuildJob {
    pub data: PathBuf,
    pub source: PathBuf,
    pub frames: PathBuf,
    pub out: PathBuf,
    pub progress_file: PathBuf,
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
}

/// What a build answers: the report, or the stable kind it failed with.
pub type Built = std::result::Result<BuildReport, &'static str>;

/// What the program says it made: the hash of the package and every file of it.
pub struct BuildReport {
    pub hash: String,
    pub files: Vec<AvatarPackageFile>,
}
