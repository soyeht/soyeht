//! Pushing the branch of a folder to its origin (contract 26, section 8.4, slice M14): the one
//! thing a move does to a remote, and only when the person asked for it, with the credentials the
//! person's own git has on this computer.
//!
//! It runs as every other git of a move: no hook, no filter program and no prompt the person's
//! configuration or the repository names. The push is of the branch to the branch of the same
//! name and it is never forced, so a branch origin has moved elsewhere is refused, not replaced.

use super::{Result, rules::Rules, source::open_branch};
use std::path::Path;

/// The branch that was pushed and the commit it is at.
pub struct Pushed {
    pub branch: String,
    pub head: String,
}

/// Pushes the branch `folder` has checked out to `origin`.
pub fn push(folder: &Path, rules: &Rules) -> Result<Pushed> {
    let (git, branch, head) = open_branch(folder, rules)?;
    let reference = format!("refs/heads/{branch}");
    git.call([
        "push",
        "--no-verify",
        "--no-recurse-submodules",
        "--quiet",
        "origin",
        &format!("{reference}:{reference}"),
    ])
    .within(soyeht_process::Limits::new(
        rules.limits.fetch_timeout,
        rules.limits.command.stdout_bytes,
    ))
    .run()?;
    Ok(Pushed { branch, head })
}
