//! The branch the arrival lands on (contract 26, section 5.3): a branch that is checked out is
//! never moved, and a branch with commits the head lacks is never overwritten.

use super::{
    Error, Result,
    git::{Git, is_move_id, is_object_id, text_of},
    receive::Received,
    rules::Rules,
};
use std::path::Path;

/// What a move branch is called: this prefix, the original name, and the first characters of the
/// move's id.
const MOVE_PREFIX: &str = "soyeht/move/";
const ID_CHARACTERS: usize = 8;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BranchKind {
    /// No branch of the name exists: it is made at the head.
    New,
    /// The branch exists, is checked out nowhere, and is behind the head or equal to it: it moves
    /// to the head, with its old value checked.
    Advance { from: String },
    /// The branch is in use or has commits of its own: the arrival lands on a branch of its own
    /// name, at the head.
    MoveBranch,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BranchPlan {
    /// The branch the arrival's worktree is on.
    pub name: String,
    /// The branch the session was on.
    pub original: String,
    pub kind: BranchKind,
}

/// Reads the repository and says which row of the branch table applies. It changes nothing; the
/// caller keeps the answer with the move, so that a repeated step is the same step.
pub fn plan_branch(repository: &Path, rules: &Rules, received: &Received) -> Result<BranchPlan> {
    plan_of(
        repository,
        rules,
        (&received.move_id, &received.branch, Some(&received.head)),
        false,
    )
}

/// What `plan_branch` would say before the move's commits are here: the branch a session of
/// `branch` arrives on, as far as this repository tells. A head this repository does not have yet
/// cannot be compared with a branch that is free, so such a branch is taken to advance; the plan
/// made when the work arrives is the one that holds.
pub fn expect_branch(
    repository: &Path,
    rules: &Rules,
    move_id: &str,
    branch: &str,
    head: Option<&str>,
) -> Result<BranchPlan> {
    plan_of(repository, rules, (move_id, branch, head), true)
}

/// `estimate` is true only for a plan made before the work is here: a head that is not in the
/// repository then says nothing against a free branch. A plan the work is written by never
/// trusts a head it cannot compare, since it moves the branch and could orphan commits.
fn plan_of(
    repository: &Path,
    rules: &Rules,
    named: (&str, &str, Option<&str>),
    estimate: bool,
) -> Result<BranchPlan> {
    let (move_id, branch, head) = named;
    if !is_move_id(move_id) || head.is_some_and(|head| !is_object_id(head)) {
        return Err(Error::ManifestInvalid);
    }
    let git = open(repository, rules)?;
    if branch.starts_with('-')
        || !git
            .call(["check-ref-format", &format!("refs/heads/{branch}")])
            .succeeds()?
    {
        return Err(Error::ManifestInvalid);
    }
    let reference = format!("refs/heads/{branch}");
    let kind = match current(&git, &reference)? {
        None => BranchKind::New,
        Some(from) => {
            let free = !checked_out(&git, &reference)?;
            let behind = match head {
                Some(head) if has_commit(&git, head)? => is_ancestor(&git, &from, head)?,
                _ => estimate,
            };
            if free && behind {
                BranchKind::Advance { from }
            } else {
                BranchKind::MoveBranch
            }
        }
    };
    let name = match kind {
        BranchKind::MoveBranch => move_branch(branch, move_id),
        _ => branch.to_owned(),
    };
    Ok(BranchPlan {
        name,
        original: branch.to_owned(),
        kind,
    })
}

fn has_commit(git: &Git, id: &str) -> Result<bool> {
    git.call(["cat-file", "-e", &format!("{id}^{{commit}}")])
        .succeeds()
}

impl BranchPlan {
    /// Makes the branch (or moves it) to the head, refusing when it is not where the plan saw it.
    /// A branch already at the head is the same step done twice.
    pub fn create(&self, repository: &Path, rules: &Rules, received: &Received) -> Result<()> {
        let git = open(repository, rules)?;
        let reference = format!("refs/heads/{}", self.name);
        let old = match &self.kind {
            BranchKind::Advance { from } => {
                if checked_out(&git, &reference)? {
                    return Err(Error::BranchChanged);
                }
                from.clone()
            }
            BranchKind::New | BranchKind::MoveBranch => "0".repeat(received.head.len()),
        };
        if git
            .call(["update-ref", &reference, &received.head, &old])
            .succeeds()?
        {
            return Ok(());
        }
        match current(&git, &reference)? {
            Some(now) if now == received.head => Ok(()),
            _ => Err(Error::BranchChanged),
        }
    }
}

fn open(repository: &Path, rules: &Rules) -> Result<Git> {
    let repository = soyeht_platform::fs::canonicalize(repository)?;
    Git::open(&repository, rules.limits.command)
}

fn current(git: &Git, reference: &str) -> Result<Option<String>> {
    let found = git
        .call([
            "rev-parse",
            "--verify",
            "-q",
            &format!("{reference}^{{commit}}"),
        ])
        .run_any()?;
    if !found.status.success() {
        return Ok(None);
    }
    Ok(Some(text_of(found)?.trim().to_owned()))
}

/// Whether any worktree of the repository, the person's own checkout included, has the branch.
fn checked_out(git: &Git, reference: &str) -> Result<bool> {
    let listing = git.call(["worktree", "list", "--porcelain"]).text()?;
    let wanted = format!("branch {reference}");
    Ok(listing.lines().any(|line| line == wanted))
}

fn is_ancestor(git: &Git, branch: &str, head: &str) -> Result<bool> {
    git.call(["merge-base", "--is-ancestor", branch, head])
        .succeeds()
}

/// `soyeht/move/<name>/<first characters of the id>`, where `<name>` is the branch without an
/// earlier move's prefix and trailing id, so a second move of the same work does not nest.
fn move_branch(original: &str, move_id: &str) -> String {
    let name = original
        .strip_prefix(MOVE_PREFIX)
        .map_or(original, without_move_id);
    let id: String = move_id.chars().take(ID_CHARACTERS).collect();
    format!("{MOVE_PREFIX}{name}/{id}")
}

fn without_move_id(name: &str) -> &str {
    match name.rsplit_once('/') {
        Some((rest, id)) if !rest.is_empty() && is_move_id(id) && id.len() <= ID_CHARACTERS => rest,
        _ => name,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_move_branch_does_not_nest() {
        let id = "0123456789abcdef";
        assert_eq!(move_branch("feat/x", id), "soyeht/move/feat/x/01234567");
        assert_eq!(
            move_branch("soyeht/move/feat/x/89abcdef", id),
            "soyeht/move/feat/x/01234567"
        );
        assert_eq!(
            move_branch("soyeht/move/solo", id),
            "soyeht/move/solo/01234567"
        );
    }
}
