//! A project the target does not have (contract 26, section 5.2, slice M11): the target clones the
//! origin the move names, with its own credentials, so that the move has a repository to put the
//! work in.
//!
//! The clone runs as every other git of a move: no hook, no filter program and no file monitor the
//! person's configuration names, no prompt and no Git LFS download. The address is the sender's
//! text, so the protocols git may speak are an argument (`ext::` and the like never are), and the
//! clone takes the template of no one (`--template=`: no hook is copied into the new repository).

use super::{Error, Result, git::Git};
use crate::GitEnvironment;
use std::path::{Component, Path, PathBuf};

/// Clones `origin` into the new folder `name` under `parent`, which must exist, and returns the
/// folder. `protocols` is what git's `GIT_ALLOW_PROTOCOL` takes (`https:ssh:git`). Git never waits
/// on a person (`remote_access`). A folder is the caller's: git removes the one it made when the
/// clone fails, and one that a deadline cut short stays for the caller, who owns the name, to
/// remove.
pub fn clone(
    origin: &str,
    parent: &Path,
    name: &str,
    protocols: &str,
    environment: GitEnvironment,
    limits: soyeht_process::Limits,
) -> Result<PathBuf> {
    // One plain component: the folder is made by git, under `parent`, and nowhere else.
    let mut parts = Path::new(name).components();
    let plain = matches!(
        (parts.next(), parts.next()),
        (Some(Component::Normal(part)), None) if part == name
    );
    if !plain || origin.is_empty() || origin.starts_with('-') {
        return Err(Error::ManifestInvalid);
    }
    let folder = parent.join(name);
    if folder.exists() {
        return Err(Error::Io(std::io::ErrorKind::AlreadyExists));
    }
    super::git::require_modern_git(environment, limits)?;
    let git = Git::open_arrival(parent, environment, limits)?;
    git.call([
        "clone",
        "--quiet",
        "--no-tags",
        "--no-recurse-submodules",
        "--template=",
        "--origin",
        "origin",
        "--",
        origin,
        name,
    ])
    .remote_access(protocols)
    .within(limits)
    .run()?;
    Ok(folder)
}
