use super::{
    Result,
    plan::{LeftBehind, plan},
    rules::Rules,
    source::Source,
};
use std::path::{Path, PathBuf};

/// What `move.check` shows the person before anything is stopped: that the folder can be carried,
/// what stays behind, and about how much the work weighs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Inspection {
    pub branch: String,
    pub head: String,
    /// The folder relative to the repository root.
    pub subfolder: PathBuf,
    /// The URL of the `origin` remote, as the repository has it, which may hold credentials.
    pub origin: String,
    /// How many tracked files the work changes, and how many new files it carries.
    pub changed_files: usize,
    pub new_files: usize,
    pub left_behind: LeftBehind,
    /// The size on disk of the changed and new files that would travel.
    pub work_bytes: u64,
}

/// Reads the folder and refuses what a move cannot carry exactly (contract 26, section 7.2, the
/// refusals that git decides). It changes nothing in the folder or its repository.
pub fn inspect(folder: &Path, rules: &Rules) -> Result<Inspection> {
    let source = Source::open(folder, rules)?;
    let files = plan(&source, rules, true)?;
    Ok(Inspection {
        branch: source.branch.clone(),
        head: source.head.clone(),
        subfolder: source.subfolder.clone(),
        origin: source.origin.clone(),
        changed_files: files.changed,
        new_files: files.untracked.len(),
        left_behind: files.left_behind,
        work_bytes: files.work_bytes,
    })
}
