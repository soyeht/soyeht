//! A submodule is a repository of its own, and a commit of this one can only point at it. The
//! pointer is worth carrying only when the target can get what it points at.

use super::{
    Refusal, Result,
    git::Git,
    rules::{Rules, cut},
    source::Source,
};

/// The submodules of the index (entries of mode 160000), as `(staged commit, path)`.
fn gitlinks(listing: &[u8]) -> Vec<(String, String)> {
    listing
        .split(|byte| *byte == 0)
        .filter_map(|entry| std::str::from_utf8(entry).ok())
        .filter_map(|entry| {
            let (meta, path) = entry.split_once('\t')?;
            let oid = meta.strip_prefix("160000 ")?.split(' ').next()?;
            Some((oid.to_owned(), path.to_owned()))
        })
        .collect()
}

/// Refuses the first submodule whose checked-out or staged commit no remote has, or whose files
/// have changes of their own. A submodule that was never initialized here holds nothing of ours.
pub(super) fn check(source: &Source, rules: &Rules) -> Result<()> {
    let listed = source
        .git
        .call(["ls-files", "-s", "-z"])
        .index(source.index.path())
        .run()?;
    for (staged, path) in gitlinks(&listed.stdout) {
        if !pushed(source, rules, &staged, &path)? {
            let name = cut(&path, rules.limits.listed_name_bytes);
            return Err(Refusal::SubmoduleUnpushed(name).into());
        }
    }
    Ok(())
}

fn pushed(source: &Source, rules: &Rules, staged: &str, path: &str) -> Result<bool> {
    let directory = source.git.root().join(path);
    if !directory.join(".git").exists() {
        return Ok(true);
    }
    let inside = Git::open(&directory, rules)?;
    let head = inside
        .call(["rev-parse", "--verify", "-q", "HEAD"])
        .run_any()?;
    if !head.status.success() {
        return Ok(true);
    }
    let head = String::from_utf8_lossy(&head.stdout).trim().to_owned();
    // `dirty` leaves a submodule of the submodule alone, so git starts nothing it configures.
    let status = inside
        .call(["status", "--porcelain", "-z", "--ignore-submodules=dirty"])
        .run()?;
    if !status.stdout.is_empty() {
        return Ok(false);
    }
    Ok(on_remote(&inside, &head)? && (staged == head || on_remote(&inside, staged)?))
}

fn on_remote(inside: &Git, commit: &str) -> Result<bool> {
    let remote = inside
        .call([
            "for-each-ref",
            "--count=1",
            "--contains",
            commit,
            "refs/remotes",
        ])
        .run_any()?;
    Ok(remote.status.success() && !remote.stdout.is_empty())
}
