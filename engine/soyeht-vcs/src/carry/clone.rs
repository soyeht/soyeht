//! A project the target does not have (contract 26, section 5.2, slice M11): the target clones the
//! origin the move names, with its own credentials, so that the move has a repository to put the
//! work in.
//!
//! The clone runs as every other git of a move: no hook, no filter program and no file monitor the
//! person's configuration names, no prompt and no Git LFS download. The address is the sender's
//! text, so the protocols git may speak are an argument (`ext::` and the like never are), and the
//! clone takes the template of no one (`--template=`: no hook is copied into the new repository).

use super::{Error, Result, git::Git};
use std::path::{Component, Path, PathBuf};

/// Clones `origin` into the folder `name` under `parent`, which must exist, and returns the
/// folder. The folder is new or an empty one the caller reserved. `protocols` is what git's
/// `GIT_ALLOW_PROTOCOL` takes (`https:ssh:git`). A failed clone leaves no folder behind. Git never
/// waits on a person: no terminal prompt, no credential manager window and no ssh question, so a
/// clone that needs one fails.
pub fn clone(
    origin: &str,
    parent: &Path,
    name: &str,
    protocols: &str,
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
    if !is_free(&folder) {
        return Err(Error::Io(std::io::ErrorKind::AlreadyExists));
    }
    super::git::require_modern_git(limits)?;
    let git = Git::open(parent, limits)?;
    let cloned = git
        .call([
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
        .env("GIT_ALLOW_PROTOCOL", protocols)
        .env("GCM_INTERACTIVE", "never")
        .env("GIT_SSH_COMMAND", "ssh -o BatchMode=yes")
        .within(limits)
        .run();
    match cloned {
        Ok(_) => Ok(folder),
        Err(error) => {
            // ignored: the clone's own failure is what the caller is told; a folder that stays is
            // the caller's staging folder, which it removes again
            std::fs::remove_dir_all(&folder).unwrap_or_default();
            Err(error)
        }
    }
}

/// A folder a clone may fill: none yet, or an empty one.
fn is_free(folder: &Path) -> bool {
    match std::fs::read_dir(folder) {
        Ok(mut entries) => entries.next().is_none(),
        Err(error) => error.kind() == std::io::ErrorKind::NotFound,
    }
}
