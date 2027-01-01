//! Which files of the folder travel, which stay, and the refusals that need a look at them.

use super::{
    Error, Refusal, Result,
    git::Git,
    lfs,
    rules::{Listing, Rules, cut},
    source::Source,
    submodule,
};
use std::{collections::BTreeSet, fs, path::Path};

/// What stays on the source, for the person to read.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LeftBehind {
    /// How many files an ignore rule hides; how many folders, when the files are too many.
    pub ignored: usize,
    /// Untracked files over the size limit.
    pub large: Listing,
    /// Files whose name says they are secrets, tracked (with a change that stays) or not.
    pub secrets: Listing,
}

pub(super) struct FilePlan {
    /// Tracked files read again from disk.
    pub(super) tracked: Vec<String>,
    /// Tracked files with a secret name: the commits keep the head's version of them.
    pub(super) tracked_secrets: Vec<String>,
    /// Untracked files that travel.
    pub(super) untracked: Vec<String>,
    pub(super) left_behind: LeftBehind,
    /// How many tracked files the work changes (a deleted one included) and carries.
    pub(super) changed: usize,
    /// What the work weighs on disk, as an estimate.
    pub(super) work_bytes: u64,
}

pub(super) fn plan(source: &Source, rules: &Rules, count_ignored_files: bool) -> Result<FilePlan> {
    let git = &source.git;
    let index = source.index.path();
    let tracked = git
        .call(["ls-files", "-z", "--cached"])
        .index(index)
        .names()?;
    let others = git
        .call(["ls-files", "-z", "--others", "--exclude-standard"])
        .index(index)
        .names()?;
    // A folder with a repository of its own is listed as one entry that ends in a slash.
    if let Some(nested) = others.iter().find(|name| name.ends_with('/')) {
        let name = cut(nested.trim_end_matches('/'), rules.limits.listed_name_bytes);
        return Err(Refusal::NestedRepository(name).into());
    }
    submodule::check(source, rules)?;
    let changed = changed_tracked(source)?;
    let (mut tracked_secrets, tracked): (Vec<String>, Vec<String>) =
        tracked.into_iter().partition(|name| rules.is_secret(name));
    let (secret_untracked, others): (Vec<String>, Vec<String>) =
        others.into_iter().partition(|name| rules.is_secret(name));
    let (large, untracked) = split_large(git.root(), others, rules);
    let changed_secrets: Vec<String> = changed
        .iter()
        .filter(|name| rules.is_secret(name))
        .cloned()
        .collect();
    for name in &changed_secrets {
        if !tracked_secrets.contains(name) {
            tracked_secrets.push(name.clone());
        }
    }
    let secrets: Vec<String> = changed_secrets
        .into_iter()
        .chain(secret_untracked)
        .collect();
    let changed: Vec<String> = changed
        .into_iter()
        .filter(|name| !rules.is_secret(name))
        .collect();
    let work_bytes = size_of_all(git.root(), changed.iter().chain(&untracked));
    let changed_count = changed.len();
    let paths: Vec<String> = changed.into_iter().chain(untracked.clone()).collect();
    lfs::check(source, &paths)?;
    if work_bytes > rules.limits.git_bytes {
        return Err(Refusal::TooLarge {
            bytes: work_bytes,
            limit: rules.limits.git_bytes,
        }
        .into());
    }
    let ignored = if count_ignored_files {
        count_ignored(git, index)?
    } else {
        0
    };
    Ok(FilePlan {
        tracked,
        tracked_secrets,
        untracked,
        left_behind: LeftBehind {
            ignored,
            large: Listing::of(large, &rules.limits),
            secrets: Listing::of(secrets, &rules.limits),
        },
        changed: changed_count,
        work_bytes,
    })
}

/// The untracked files split into those over the size limit and those that travel. A file that
/// is neither a regular file nor a link (a socket, a pipe) cannot be carried and is dropped.
fn split_large(root: &Path, names: Vec<String>, rules: &Rules) -> (Vec<String>, Vec<String>) {
    let mut large = Vec::new();
    let mut carried = Vec::new();
    for name in names {
        match fs::symlink_metadata(root.join(&name)) {
            Ok(meta) if meta.is_file() || meta.is_symlink() => {
                if meta.len() > rules.limits.file_bytes {
                    large.push(name);
                } else {
                    carried.push(name);
                }
            }
            // ignored: a file that vanished since it was listed, or that is not a regular file,
            // has no content to carry
            Ok(_) | Err(_) => {}
        }
    }
    (large, carried)
}

/// The tracked files whose content differs from the head's, in the working tree or the index.
fn changed_tracked(source: &Source) -> Result<Vec<String>> {
    let git = &source.git;
    let index = source.index.path();
    // The refresh brings the copy's recorded stat data up to date, so a file that was only
    // touched is not called changed. It exits with 1 when it finds something to update.
    git.call(["update-index", "-q", "--refresh"])
        .index(index)
        .run_any()?;
    let mut names = BTreeSet::new();
    for cached in [false, true] {
        let mut args = vec!["diff-index"];
        if cached {
            args.push("--cached");
        }
        args.extend([
            "--name-only",
            "-z",
            "--no-renames",
            "--ignore-submodules=dirty",
            &source.head,
        ]);
        names.extend(git.call(args).index(index).names()?);
    }
    Ok(names.into_iter().collect())
}

fn size_of_all<'a>(root: &Path, names: impl Iterator<Item = &'a String>) -> u64 {
    names
        .map(|name| match fs::symlink_metadata(root.join(name)) {
            Ok(meta) => meta.len(),
            // ignored: a deleted file adds nothing to carry
            Err(_) => 0,
        })
        .fold(0, u64::saturating_add)
}

/// The files an ignore rule hides. A tree of build output can name more files than the output
/// of one command may hold, or take longer than the deadline; then the folders are counted
/// instead.
fn count_ignored(git: &Git, index: &Path) -> Result<usize> {
    let every = git
        .call([
            "ls-files",
            "-z",
            "--others",
            "--ignored",
            "--exclude-standard",
        ])
        .index(index)
        .run();
    let listed = match every {
        Err(Error::Command(crate::Error::OutputTooLarge | crate::Error::TimedOut)) => git
            .call([
                "ls-files",
                "-z",
                "--others",
                "--ignored",
                "--exclude-standard",
                "--directory",
            ])
            .index(index)
            .run()?,
        other => other?,
    };
    Ok(listed.stdout.iter().filter(|byte| **byte == 0).count())
}
