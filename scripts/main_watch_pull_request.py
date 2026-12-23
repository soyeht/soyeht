"""The pull requests the post-merge watch opens and merges by itself (ADR 0092, ADR 0221): a
branch of its own, pushed as a new branch and never forced, then `gh pr create` and
`gh pr merge --squash`.
"""

from __future__ import annotations

import subprocess
from collections.abc import Iterator
from contextlib import contextmanager
from pathlib import Path
from typing import Callable

import gate_worktree

# Used when the checkout has no git identity of its own.
FALLBACK_IDENTITY = ("-c", "user.name=main watch", "-c", "user.email=main-watch@users.noreply.github.com")


class MergeFailed(RuntimeError):
    """The pull request is open and could not be merged."""

    def __init__(self, url: str, reason: str):
        super().__init__(reason)
        self.url = url


class Blocked(RuntimeError):
    """The branch was pushed and no pull request was opened: `blocked` gave a reason."""


def identity(root: Path) -> list[str]:
    configured = gate_worktree.git(root, "config", "user.name", check=False)
    return [] if configured else list(FALLBACK_IDENTITY)


def run_command(arguments: list[str], cwd: Path) -> str:
    result = subprocess.run(arguments, cwd=cwd, capture_output=True, text=True)
    if result.returncode:
        detail = (result.stderr or result.stdout).strip().splitlines()
        raise RuntimeError(f"{' '.join(arguments[:3])}: {detail[-1] if detail else 'failed'}")
    return result.stdout.strip()


@contextmanager
def local_branch(root: Path, tree: Path, branch: str) -> Iterator[None]:
    """Removes the worktree `tree` and the local `branch` made inside the block, however it ends."""
    try:
        yield
    finally:
        gate_worktree.git(root, "worktree", "remove", "--force", str(tree), check=False)
        gate_worktree.git(root, "branch", "-D", branch, check=False)


def delete_branch(root: Path, branch: str) -> None:
    """Delete a branch this script pushed: best effort, a leftover branch is harmless."""
    subprocess.run(["git", "push", "origin", "--delete", branch], cwd=root, capture_output=True)


def land(root: Path, branch: str, title: str, body: str, gh: list[str],
         blocked: Callable[[], str | None] = lambda: None) -> str:
    """Push the branch, open the pull request and merge it; its address. `blocked` is asked after
    the push, which can take minutes (the pre-push hook), and before anything is opened."""
    run_command(["git", "push", "origin", f"{branch}:refs/heads/{branch}"], root)
    reason = blocked()
    if reason:
        delete_branch(root, branch)
        raise Blocked(reason)
    url = run_command([*gh, "pr", "create", "--base", "main", "--head", branch,
                       "--title", title, "--body", body], root).splitlines()[-1]
    try:
        run_command([*gh, "pr", "merge", url, "--squash"], root)
    except RuntimeError as error:
        raise MergeFailed(url, str(error)) from None
    return url
