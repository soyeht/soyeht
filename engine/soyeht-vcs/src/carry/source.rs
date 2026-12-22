//! Opening the source folder: the repository, the branch, the head, and the refusals that need
//! no look at the files.

use super::{
    Operation, Refusal, Result,
    git::{Git, origin_of, text_of},
    rules::Rules,
};
use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

/// A copy of the repository's index that the move reads and writes instead of the real one, so
/// the person's index is never touched. It sits beside the real index, where a split index finds
/// its shared file, and goes when the move's call ends.
pub(super) struct TempIndex(PathBuf);

static COPIES: AtomicU64 = AtomicU64::new(0);

impl TempIndex {
    pub(super) fn copy_of(git: &Git) -> Result<Self> {
        let real = git_path(git, "index")?;
        let directory = real.parent().ok_or(Refusal::NoRepository)?;
        let number = COPIES.fetch_add(1, Ordering::Relaxed);
        let name = format!("soyeht-move-{}-{number}.index", std::process::id());
        // Made before the file, so a copy that fails halfway is removed too.
        let copy = Self(directory.join(name));
        match copy_with_its_time(&real, &copy.0) {
            Ok(()) => {}
            // A repository with no index yet has nothing staged: the copy starts empty.
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
        Ok(copy)
    }

    pub(super) fn path(&self) -> &Path {
        &self.0
    }
}

/// Copies an index with its modification time, which is part of what it says. Git reads a file
/// again when the file is not older than the index, because a change of the same size made then
/// leaves the recorded size and times as they were. Beside a copy dated now, a file changed right
/// after it was staged passes for the staged one, and the move leaves the change behind. The time
/// is read before the copy, so an index rewritten meanwhile only makes git read more files.
fn copy_with_its_time(real: &Path, copy: &Path) -> io::Result<()> {
    let written = fs::metadata(real)?.modified()?;
    fs::copy(real, copy)?;
    fs::File::options()
        .write(true)
        .open(copy)?
        .set_modified(written)
}

impl Drop for TempIndex {
    fn drop(&mut self) {
        // ignored: the copy is a scratch file; one that cannot be removed is overwritten by the
        // next call of the same name or removed with the repository
        let _ = fs::remove_file(&self.0);
    }
}

pub(super) struct Source {
    pub(super) git: Git,
    /// The pane's folder relative to the repository root.
    pub(super) subfolder: PathBuf,
    pub(super) branch: String,
    pub(super) head: String,
    /// The URL of the `origin` remote, as the repository has it.
    pub(super) origin: String,
    pub(super) index: TempIndex,
}

impl Source {
    pub(super) fn open(folder: &Path, rules: &Rules) -> Result<Self> {
        let (git, subfolder) = discover(folder, rules)?;
        // A rebase leaves the head detached, so what git is in the middle of comes first.
        check_busy(&git)?;
        let branch = current_branch(&git)?;
        let head = head_commit(&git)?;
        let index = TempIndex::copy_of(&git)?;
        let unmerged = git
            .call(["ls-files", "-u", "-z"])
            .index(index.path())
            .run()?;
        if !unmerged.stdout.is_empty() {
            return Err(Refusal::Conflicts.into());
        }
        let origin = origin_of(&git)?;
        Ok(Self {
            git,
            subfolder,
            branch,
            head,
            origin,
            index,
        })
    }
}

/// The repository of `folder` with its branch and head, for what needs no copy of the index: the
/// refusals that say there is nothing to push (no repository, git in the middle of something, no
/// branch, no origin).
pub(super) fn open_branch(folder: &Path, rules: &Rules) -> Result<(Git, String, String)> {
    let (git, _) = discover(folder, rules)?;
    check_busy(&git)?;
    let branch = current_branch(&git)?;
    let head = head_commit(&git)?;
    origin_of(&git)?;
    Ok((git, branch, head))
}

/// The repository's root, hardened git on it, and the folder's place under the root.
pub(super) fn discover(folder: &Path, rules: &Rules) -> Result<(Git, PathBuf)> {
    let folder = soyeht_platform::fs::canonicalize(folder).map_err(|_| Refusal::NoRepository)?;
    // A folder with no repository above it is answered without starting git.
    if !folder
        .ancestors()
        .any(|directory| directory.join(".git").exists())
    {
        return Err(Refusal::NoRepository.into());
    }
    let limits = rules.limits.command;
    let probe = Git::open(&folder, limits)?;
    let printed = probe.call(["rev-parse", "--show-toplevel"]).run_any()?;
    if !printed.status.success() {
        return Err(Refusal::NoRepository.into());
    }
    let printed = text_of(printed)?;
    let root = soyeht_platform::fs::canonicalize(Path::new(printed.trim()))
        .map_err(|_| Refusal::NoRepository)?;
    let subfolder = folder
        .strip_prefix(&root)
        .map_err(|_| Refusal::NoRepository)?
        .to_owned();
    let git = if root == folder {
        probe
    } else {
        Git::open(&root, limits)?
    };
    Ok((git, subfolder))
}

fn current_branch(git: &Git) -> Result<String> {
    let named = git.call(["symbolic-ref", "-q", "HEAD"]).run_any()?;
    if !named.status.success() {
        return Err(Refusal::DetachedHead.into());
    }
    let full = text_of(named)?;
    full.trim()
        .strip_prefix("refs/heads/")
        .map(str::to_owned)
        .ok_or(super::Error::Refused(Refusal::DetachedHead))
}

fn head_commit(git: &Git) -> Result<String> {
    let found = git
        .call(["rev-parse", "--verify", "-q", "HEAD^{commit}"])
        .run_any()?;
    if !found.status.success() {
        return Err(Refusal::NoCommits.into());
    }
    Ok(text_of(found)?.trim().to_owned())
}

/// What git is in the middle of, from the files it leaves in its directory.
const OPERATIONS: [(&str, Operation); 6] = [
    ("rebase-merge", Operation::Rebase),
    ("rebase-apply", Operation::Rebase),
    ("MERGE_HEAD", Operation::Merge),
    ("CHERRY_PICK_HEAD", Operation::CherryPick),
    ("REVERT_HEAD", Operation::Revert),
    ("BISECT_LOG", Operation::Bisect),
];

fn check_busy(git: &Git) -> Result<()> {
    let mut arguments = vec!["rev-parse".to_owned()];
    for (name, _) in OPERATIONS {
        arguments.push("--git-path".to_owned());
        arguments.push(name.to_owned());
    }
    let printed = git.call(&arguments).text()?;
    for ((_, operation), path) in OPERATIONS.iter().zip(printed.lines()) {
        if git.root().join(path).exists() {
            return Err(Refusal::GitBusy(*operation).into());
        }
    }
    Ok(())
}

/// A path inside git's directory for this working tree, absolute.
pub(super) fn git_path(git: &Git, name: &str) -> Result<PathBuf> {
    let printed = git.call(["rev-parse", "--git-path", name]).text()?;
    Ok(git.root().join(printed.trim()))
}
