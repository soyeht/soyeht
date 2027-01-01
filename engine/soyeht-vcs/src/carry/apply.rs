//! Writing the carried work into a worktree, with git's own checks and the move's.

use super::{
    Error, Result,
    git::{Git, require_modern_git, text_of},
    paths::check_trees,
    receive::Received,
    rules::Rules,
    source::TempIndex,
};
use std::path::Path;

/// Puts the work in `worktree`, which must be a clean checkout of the head, so that its files
/// and index are what the source's were: tracked files modified, new files untracked, staged
/// files staged. It writes through git's own two-tree update, which never overwrites a file it
/// did not put there, and it checks the result against the commits.
///
/// The paths are checked first, and a refusal leaves the worktree as it was. The worktree is the
/// engine's to make and to clean; this never touches another folder, with one exception: when
/// `Rules::fold_case` is `None` the module asks the file system by writing and removing a hidden
/// file in the folder above the repository. A caller that knows the answer passes it.
pub fn apply(worktree: &Path, rules: &Rules, received: &Received) -> Result<()> {
    require_modern_git(rules.environment, rules.limits.command)?;
    let worktree = soyeht_platform::fs::canonicalize(worktree)?;
    let git = Git::open_arrival(&worktree, rules.environment, rules.limits.command)?;
    check_trees(&git, rules, received)?;
    ensure_clean(&git, received)?;
    fill_sparse(&git, &received.head)?;
    let Some(work) = &received.work else {
        return Ok(());
    };
    git.call([
        "read-tree",
        "--no-sparse-checkout",
        "--no-recurse-submodules",
        "-m",
        "-u",
        &received.head,
        work,
    ])
    .run()?;
    let index = received.staged.as_deref().unwrap_or(&received.head);
    git.call(["read-tree", index]).run()?;
    // The index was read from a tree, so it holds no file data; a refresh records it.
    git.call(["update-index", "-q", "--refresh"]).run_any()?;
    verify(&git, received, work)?;
    stage_submodules(&git, index, work)
}

/// The worktree of a repository with a sparse checkout has only the files of the chosen folders,
/// and its index hides that the others are missing. The work can be in any of them, so all are
/// put on the disk; the repository's own setting stays.
fn fill_sparse(git: &Git, head: &str) -> Result<()> {
    let sparse = git
        .call(["config", "--type=bool", "core.sparseCheckout"])
        .run_any()?;
    if sparse.stdout.trim_ascii() != b"true" {
        return Ok(());
    }
    git.call(["read-tree", "--no-sparse-checkout", head])
        .run()?;
    // Without what the disk has in the index, the checkout would refuse the files already there.
    git.call(["update-index", "-q", "--refresh"]).run_any()?;
    git.call(["checkout-index", "-q", "-a"]).run()?;
    git.call(["update-index", "-q", "--refresh"]).run_any()?;
    Ok(())
}

/// A submodule's folder is never touched, so a newer commit of it that the source had not staged
/// has no other place to be: it is staged here.
fn stage_submodules(git: &Git, index: &str, work: &str) -> Result<()> {
    let changes = git.call(["diff-tree", "-r", "-z", index, work]).text()?;
    let mut fields = changes.split('\0');
    let mut input = Vec::new();
    // `:<old mode> <new mode> <old object> <new object> <kind>`, and then the path.
    while let (Some(change), Some(path)) = (fields.next(), fields.next()) {
        let mut parts = change.split(' ').skip(1);
        if let (Some("160000"), Some(_), Some(commit)) = (parts.next(), parts.next(), parts.next())
        {
            input.extend_from_slice(format!("160000 {commit}\t{path}\0").as_bytes());
        }
    }
    if !input.is_empty() {
        git.call(["update-index", "-z", "--index-info"])
            .input(input)
            .run()?;
    }
    Ok(())
}

fn ensure_clean(git: &Git, received: &Received) -> Result<()> {
    let head = git
        .call(["rev-parse", "--verify", "-q", "HEAD"])
        .run_any()?;
    if !head.status.success() || text_of(head)?.trim() != received.head {
        return Err(Error::WorktreeNotClean);
    }
    let status = git
        .call(["status", "--porcelain", "-z", "--ignore-submodules=dirty"])
        .run()?;
    if status.stdout.is_empty() {
        Ok(())
    } else {
        Err(Error::WorktreeNotClean)
    }
}

/// The index holds the staged tree, and every file holds what the work's commit says.
fn verify(git: &Git, received: &Received, work: &str) -> Result<()> {
    let wanted = received.staged.as_deref().unwrap_or(&received.head);
    let tree = git.call(["write-tree"]).text()?;
    let expected = git
        .call(["rev-parse", &format!("{wanted}^{{tree}}")])
        .text()?;
    if tree != expected {
        return Err(Error::ApplyMismatch);
    }
    let copy = TempIndex::copy_of(git)?;
    git.call(["read-tree", work]).index(copy.path()).run()?;
    git.call(["update-index", "-q", "--refresh"])
        .index(copy.path())
        .run_any()?;
    let differing = git
        .call(["diff-files", "--name-only", "-z", "--ignore-submodules=all"])
        .index(copy.path())
        .run()?;
    if differing.stdout.is_empty() {
        Ok(())
    } else {
        Err(Error::ApplyMismatch)
    }
}
