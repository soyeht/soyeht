"""Lower the quality baseline after the merge (ADR 0221).

A change that measures below `scripts/quality_baseline.json` passes `check_quality.py` without
editing the file. The full run on main records what it measured, and on a green run
`main_watch.py --apply` sets the file to that measurement through a pull request that changes
nothing else. It never raises a number, never acts on a red or flaky run or on a main that moved
since the run, and never opens a second pull request while one is open.
"""

from __future__ import annotations

import json
import subprocess
from dataclasses import dataclass
from pathlib import Path

import gate_worktree
from check_quality import central_object_changes
from main_watch_pull_request import (Blocked, MergeFailed, delete_branch, identity, land, local_branch,
                                     run_command)
from post_merge_editor import GREEN_RESULTS
from quality_core import BASELINE_NAME, baseline_at, differences

BRANCH_PREFIX = "main-watch/lower-baseline-"


@dataclass
class Lowering:
    # planned (dry run) | merged | open (pushed, not merged) | skipped | failed
    state: str
    entries: int
    pr: str | None = None
    reason: str | None = None
    # The commit on main that is the measured one plus this lowering alone.
    covered: str | None = None

    def line(self) -> str:
        return (f"  quality baseline, {self.entries} entries below the file: {self.state}"
                + (f" ({self.reason})" if self.reason else "") + (f" {self.pr}" if self.pr else ""))


def moved(root: Path, sha: str) -> str | None:
    """Why the measurement of `sha` no longer speaks for main, or None."""
    gate_worktree.git(root, "fetch", "origin", "main")
    head = gate_worktree.git(root, "rev-parse", "origin/main")
    return None if head == sha else f"main moved to {head[:12]}; the next pass measures it"


def open_already(root: Path, gh: list[str]) -> str | None:
    listed = run_command([*gh, "pr", "list", "--state", "open", "--limit", "500",
                          "--json", "headRefName,url"], root)
    url = next((pull["url"] for pull in json.loads(listed)
                if pull["headRefName"].startswith(BRANCH_PREFIX)), None)
    return f"a lowering pull request is open: {url}" if url else None


def pull_request_text(sha: str, entries: int) -> tuple[str, str]:
    title = f"Lower the quality baseline to what main measures at {sha[:12]}"
    body = (f"The full gate on main {sha} passed and measured {entries} entries below "
            f"`{BASELINE_NAME}`. This sets the file to that measurement. It changes no other file "
            "and raises nothing (ADR 0221). It is merged without the fast gate.")
    return title, body


def open_and_merge(root: Path, sha: str, content: str, entries: int, gh: list[str],
                   scratch: Path) -> str:
    branch = BRANCH_PREFIX + sha[:12]
    title, body = pull_request_text(sha, entries)
    tree = scratch / "baseline-tree"
    with local_branch(root, tree, branch):
        gate_worktree.git(root, "worktree", "add", "-B", branch, str(tree), sha)
        (tree / BASELINE_NAME).write_text(content)
        run_command(["git", *identity(root), "commit", "--quiet", "-m", f"{title}\n\n{body}",
                     "--", BASELINE_NAME], tree)
        url = land(root, branch, title, body, gh, blocked=lambda: moved(root, sha))
    delete_branch(root, branch)
    return url


def covered_by(root: Path, sha: str, content: str) -> str | None:
    """The head of main when it is `sha` with the lowered file and nothing else: its tree is the
    measured one, so a full run of it would say what the run of `sha` said."""
    try:
        gate_worktree.git(root, "fetch", "origin", "main")
        head = gate_worktree.git(root, "rev-parse", "origin/main")
        parent = gate_worktree.git(root, "rev-parse", f"{head}^")
        changed = gate_worktree.git(root, "diff", "--name-only", sha, head).split()
        written = gate_worktree.git(root, "show", f"{head}:{BASELINE_NAME}")
    except (RuntimeError, subprocess.CalledProcessError, OSError):
        return None  # ignored: without this proof the next pass runs the gate on the head
    same = parent == sha and changed == [BASELINE_NAME] and written == content.strip()
    return head if same else None


def publish(root: Path, sha: str, content: str, entries: int, gh: list[str],
            scratch: Path) -> Lowering:
    try:
        reason = moved(root, sha) or open_already(root, gh)
        if reason:
            return Lowering("skipped", entries, reason=reason)
        url = open_and_merge(root, sha, content, entries, gh, scratch)
    except Blocked as blocked:
        return Lowering("skipped", entries, reason=str(blocked))
    except MergeFailed as error:
        return Lowering("open", entries, pr=error.url, reason=str(error))
    except (RuntimeError, subprocess.CalledProcessError, OSError, ValueError, KeyError) as error:
        return Lowering("failed", entries, reason=str(error))
    return Lowering("merged", entries, pr=url, covered=covered_by(root, sha, content))


def lower(root: Path, record: dict, apply: bool, gh: list[str], scratch: Path) -> Lowering | None:
    """What this pass does about the baseline, or None when there is nothing to lower: the run
    was not green, it recorded no measurement, or nothing measured below the file. A problem here
    is reported and never turns a green pass into a failed one."""
    measured = record.get("quality_baseline")
    if record.get("result") not in GREEN_RESULTS or record.get("flaky_steps") or not measured:
        return None
    sha = record["sha"]
    try:
        current = baseline_at(root, sha)
        if current is None or current["version"] != measured["version"]:
            return None
        changes = differences(current, measured) + central_object_changes(current, measured)
    except (OSError, ValueError, KeyError) as error:
        return Lowering("failed", 0, reason=f"cannot compare with the baseline: {error!r}")
    entries = sum(change.direction == "IMPROVEMENT" for change in changes)
    if entries < len(changes):
        return Lowering("skipped", entries,
                        reason="the run measured above the file; a lowering raises nothing")
    if not entries:
        return None
    if not apply:
        return Lowering("planned", entries, reason="dry run; pass --apply")
    # The form of `check_quality.py --print-baseline`.
    content = json.dumps(measured, indent=2, sort_keys=True) + "\n"
    return publish(root, sha, content, entries, gh, scratch)
