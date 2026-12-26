//! The target's side of the git artifact: taking a manifest a stranger wrote and a bundle, and
//! making the commits of the move exist here, under references of the move, or refusing.

use super::{
    Error, Refusal, Result,
    bundle::{self, Header},
    capture::{Manifest, reference},
    git::{Git, is_move_id, is_object_id, require_modern_git},
    rules::Rules,
};
use std::{ffi::OsStr, path::Path};

/// A move whose commits are in the repository, under `refs/soyeht/move/<move id>/`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Received {
    pub move_id: String,
    pub branch: String,
    pub head: String,
    pub staged: Option<String>,
    pub work: Option<String>,
}

/// Checks the manifest and the bundle, gets the commits the work builds on (from the bundle, and
/// for what it left out from the repository's own `origin`), and keeps the move's commits.
///
/// Nothing the sender wrote is believed: every object name and the branch are validated, the
/// bundle may carry only the references the manifest names, a bundle that builds on no commit
/// of this repository is refused, and git checks every object it takes in.
pub fn receive(
    repository: &Path,
    rules: &Rules,
    move_id: &str,
    manifest: &Manifest,
    bundle: Option<&Path>,
) -> Result<Received> {
    validate(move_id, manifest, bundle.is_some())?;
    require_modern_git(rules.environment, rules.limits.command)?;
    let repository = soyeht_platform::fs::canonicalize(repository)?;
    let git = Git::open(&repository, rules)?;
    let branch = format!("refs/heads/{}", manifest.branch);
    // A name that starts with a dash would read as an option wherever it is passed on.
    if manifest.branch.starts_with('-') || !git.call(["check-ref-format", &branch]).succeeds()? {
        return Err(Error::ManifestInvalid);
    }
    match bundle {
        Some(path) => {
            let path = soyeht_platform::fs::canonicalize(path)?;
            take_bundle(&git, rules, move_id, manifest, &path)?;
        }
        None => take_head(&git, rules, move_id, manifest)?,
    }
    if let Err(error) = check_parents(&git, manifest) {
        forget(&git, move_id)?;
        return Err(error);
    }
    Ok(Received {
        move_id: move_id.to_owned(),
        branch: manifest.branch.clone(),
        head: manifest.head.clone(),
        staged: manifest.staged.clone(),
        work: manifest.work.clone(),
    })
}

/// The commits of the work a bundle carries, as the source named them under the move's own
/// references: the staged state and the work. The wire manifest names the branch and the head
/// only, so the target learns the others from the bundle's header, which it reads as text before
/// git reads one object. A bundle that carries neither is a head alone.
pub fn carried_work(
    bundle: &Path,
    rules: &Rules,
    move_id: &str,
) -> Result<(Option<String>, Option<String>)> {
    if !is_move_id(move_id) {
        return Err(Error::ManifestInvalid);
    }
    let header = bundle::read_header(bundle, rules.limits.command.stdout_bytes)?;
    let find = |part: &str| {
        let name = reference(move_id, part);
        header
            .references
            .iter()
            .find(|(_, known)| *known == name)
            .map(|(id, _)| id.clone())
    };
    Ok((find("staged"), find("work")))
}

fn validate(move_id: &str, manifest: &Manifest, has_bundle: bool) -> Result<()> {
    let objects = [
        Some(&manifest.head),
        manifest.staged.as_ref(),
        manifest.work.as_ref(),
    ];
    let named = objects.iter().flatten().all(|id| is_object_id(id));
    // Uncommitted work is a commit nobody else has, so it comes in a bundle.
    let carried = has_bundle || (manifest.staged.is_none() && manifest.work.is_none());
    // The staged state is a commit of the work: it is never there without it.
    let whole = manifest.staged.is_none() || manifest.work.is_some();
    if is_move_id(move_id) && named && carried && whole && !manifest.branch.is_empty() {
        Ok(())
    } else {
        Err(Error::ManifestInvalid)
    }
}

fn take_bundle(
    git: &Git,
    rules: &Rules,
    move_id: &str,
    manifest: &Manifest,
    path: &Path,
) -> Result<()> {
    let bytes = std::fs::metadata(path)?.len();
    if bytes > rules.limits.git_bytes {
        return Err(Refusal::TooLarge {
            bytes,
            limit: rules.limits.git_bytes,
        }
        .into());
    }
    let header = bundle::read_header(path, rules.limits.command.stdout_bytes)?;
    let refspecs = refspecs(&header, move_id, manifest)?;
    if header.prerequisites == 0 {
        return Err(Error::BuildsOnNothing);
    }
    if !bundle::verifies(git, path)? {
        fetch_origin(git, rules)?;
        if !bundle::verifies(git, path)? {
            return Err(Error::BaseMissing);
        }
    }
    let mut arguments: Vec<&OsStr> = ["fetch", "--quiet", "--no-tags", "--no-write-fetch-head"]
        .iter()
        .map(OsStr::new)
        .collect();
    arguments.push(OsStr::new("--no-recurse-submodules"));
    arguments.push(path.as_os_str());
    arguments.extend(refspecs.iter().map(OsStr::new));
    git.call(arguments)
        .setting("transfer.fsckObjects=true")
        .run()?;
    if !refspecs.iter().any(|spec| spec.ends_with("/head")) {
        // The bundle left the head out because origin has it: pin it like the rest.
        pin_head(git, move_id, manifest)?;
    }
    Ok(())
}

/// The references the bundle may carry are the branch (as the head) and the commits of the
/// work. Each must say the object the manifest says; every one the manifest names but the
/// branch must be there.
fn refspecs(header: &Header, move_id: &str, manifest: &Manifest) -> Result<Vec<String>> {
    let names = [
        (
            format!("refs/heads/{}", manifest.branch),
            Some(&manifest.head),
            "head",
        ),
        (
            reference(move_id, "staged"),
            manifest.staged.as_ref(),
            "staged",
        ),
        (reference(move_id, "work"), manifest.work.as_ref(), "work"),
    ];
    let mut specs = Vec::new();
    for (id, name) in &header.references {
        let Some((_, wanted, part)) = names.iter().find(|(known, _, _)| known == name) else {
            return Err(Error::BundleInvalid);
        };
        if wanted.map(String::as_str) != Some(id.as_str()) {
            return Err(Error::BundleInvalid);
        }
        specs.push(format!("{name}:{}", reference(move_id, part)));
    }
    let has = |part: &str| specs.iter().any(|spec| spec.ends_with(&format!("/{part}")));
    let complete =
        (manifest.work.is_none() || has("work")) && (manifest.staged.is_none() || has("staged"));
    // Each reference once: a name repeated is a bundle that says two things.
    let once = specs.len() <= names.len() && !has_duplicate(&specs);
    if complete && once {
        Ok(specs)
    } else {
        Err(Error::BundleInvalid)
    }
}

fn has_duplicate(specs: &[String]) -> bool {
    let mut seen = std::collections::HashSet::new();
    !specs.iter().all(|spec| seen.insert(spec.as_str()))
}

fn take_head(git: &Git, rules: &Rules, move_id: &str, manifest: &Manifest) -> Result<()> {
    let spec = format!("{}^{{commit}}", manifest.head);
    if !git.call(["cat-file", "-e", &spec]).succeeds()? {
        fetch_origin(git, rules)?;
        if !git.call(["cat-file", "-e", &spec]).succeeds()? {
            return Err(Error::BaseMissing);
        }
    }
    pin_head(git, move_id, manifest)
}

fn pin_head(git: &Git, move_id: &str, manifest: &Manifest) -> Result<()> {
    let name = reference(move_id, "head");
    let spec = format!("{}^{{commit}}", manifest.head);
    if !git.call(["cat-file", "-e", &spec]).succeeds()? {
        return Err(Error::BaseMissing);
    }
    git.call(["update-ref", &name, &manifest.head]).run()?;
    Ok(())
}

/// What the bundle left out, from the repository's own origin and the person's own credentials.
/// Whether it worked is decided by looking for the commits again, not by what git says.
fn fetch_origin(git: &Git, rules: &Rules) -> Result<()> {
    let limits = soyeht_process::Limits::new(
        rules.limits.fetch_timeout,
        rules.limits.command.stdout_bytes,
    );
    let fetched = git
        .call([
            "fetch",
            "--quiet",
            "--no-tags",
            "--no-write-fetch-head",
            "--no-recurse-submodules",
            "origin",
        ])
        .remote_access("file:https:ssh:git")
        .within(limits)
        .run_any();
    match fetched {
        Ok(_) => Ok(()),
        // ignored: an origin that cannot be reached leaves the commits missing, which the caller
        // looks for next and reports as the move's own refusal
        Err(Error::Command(_)) => Ok(()),
        Err(error) => Err(error),
    }
}

/// Takes back the references a refused move made, so that nothing of it is kept alive.
fn forget(git: &Git, move_id: &str) -> Result<()> {
    for part in ["head", "staged", "work"] {
        let name = reference(move_id, part);
        if git
            .call(["rev-parse", "--verify", "-q", &name])
            .succeeds()?
        {
            git.call(["update-ref", "-d", &name]).run()?;
        }
    }
    Ok(())
}

/// The work's commits are children of the head and of nothing else, so the files they hold are
/// the head's plus the work.
fn check_parents(git: &Git, manifest: &Manifest) -> Result<()> {
    for commit in [&manifest.staged, &manifest.work].into_iter().flatten() {
        let line = git
            .call(["rev-list", "--parents", "-n", "1", commit])
            .text()?;
        let ids: Vec<&str> = line.split_whitespace().collect();
        if ids.get(1..).unwrap_or_default() != [manifest.head.as_str()] {
            return Err(Error::ManifestInvalid);
        }
    }
    Ok(())
}
