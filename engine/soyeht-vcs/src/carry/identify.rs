//! Which repository a folder belongs to, for the target's question of which of its workspaces hold
//! the project a move comes from (contract 26, sections 2 and 9.2). It reads, and changes nothing.

use super::{Error, Refusal, Result, git::origin_of, rules::Rules, source::discover};
use std::path::PathBuf;

/// The repository a folder is in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Identity {
    /// The repository's root, in the platform's canonical form.
    pub root: PathBuf,
    /// The URL of the `origin` remote, as the repository has it, which may hold credentials. A
    /// repository with no `origin` has none.
    pub origin: Option<String>,
}

/// The repository `folder` is in, or none when it is not in one.
pub fn identify(folder: &std::path::Path, rules: &Rules) -> Result<Option<Identity>> {
    let (git, _) = match discover(folder, rules) {
        Ok(found) => found,
        Err(Error::Refused(Refusal::NoRepository)) => return Ok(None),
        Err(error) => return Err(error),
    };
    let origin = match origin_of(&git) {
        Ok(origin) => Some(origin),
        Err(Error::Refused(Refusal::NoOrigin)) => None,
        Err(error) => return Err(error),
    };
    Ok(Some(Identity {
        root: git.root().to_owned(),
        origin,
    }))
}
