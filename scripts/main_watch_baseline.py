"""Lower the quality baseline after the merge (ADR 0221).

A change that measures below `scripts/quality_baseline.json` passes `check_quality.py` without
editing the file. The full run on main records what it measured, and on a green run
`main_watch.py --lower-baseline` (or `--apply`) sets the file to that measurement through a pull
request that changes nothing else. It never raises a number, never acts on a red or flaky run or on
a main that moved since the run, and never has two of its pull requests open: one made for another
main is closed first.

`lowerings_after` gives the revert of a culprit the lowerings merged after it: without them the
file would hold the culprit's numbers lowered while the revert restores what was measured before.
"""

from __future__ import annotations

import json
import subprocess
from dataclasses import dataclass
from pathlib import Path

import gate_worktree
from check_quality import CENTRAL_OBJECT_KEY, central_object_changes
from main_watch_pull_request import (Blocked, MergeFailed, delete_branch, identity, land, local_branch,
                                     run_command)
from post_merge_editor import GREEN_RESULTS
from quality_core import BASELINE_NAME, PANIC_KEY, SWALLOWED_KEY, baseline_at, differences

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


def close_stale(root: Path, gh: list[str], sha: str) -> str | None:
    """Close the lowerings made for another main, which must not be merged any more, and delete
    their branches. The one made for `sha`, if it is open, is why no other is opened."""
    listed = run_command([*gh, "pr", "list", "--state", "open", "--limit", "500",
                          "--json", "headRefName,url,isCrossRepository"], root)
    ours = [pull for pull in json.loads(listed)
            if pull["headRefName"].startswith(BRANCH_PREFIX) and not pull["isCrossRepository"]]
    current = None
    for pull in ours:
        if pull["headRefName"] == BRANCH_PREFIX + sha[:12]:
            current = f"a lowering pull request is open: {pull['url']}"
            continue
        run_command([*gh, "pr", "close", pull["url"]], root)
        delete_branch(root, pull["headRefName"])
    return current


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
        if gate_worktree.git(root, "ls-remote", "--heads", "origin", branch):
            delete_branch(root, branch)  # left by a pull request that was closed by hand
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
        reason = moved(root, sha) or close_stale(root, gh, sha)
        if reason:
            return Lowering("skipped", entries, reason=reason)
        url = open_and_merge(root, sha, content, entries, gh, scratch)
    except Blocked as blocked:
        return Lowering("skipped", entries, reason=str(blocked))
    except MergeFailed as error:
        return Lowering("open", entries, pr=error.url, reason=str(error))
    except (RuntimeError, subprocess.CalledProcessError, OSError, ValueError, KeyError,
            TypeError) as error:
        return Lowering("failed", entries, reason=str(error))
    return Lowering("merged", entries, pr=url, covered=covered_by(root, sha, content))


def holds_counts(value: object, names: object = ()) -> bool:
    """Whether `value` maps names to whole numbers, with every one of `names` among them."""
    return (isinstance(value, dict) and set(names) <= value.keys()
            and all(type(count) is int for count in value.values()))


def same_form(measured: object, current: dict) -> bool:
    """Whether a recorded measurement has the form of the baseline file: its keys, with counts
    that are whole numbers. The record is a file of the machine, not something to trust."""
    if not isinstance(measured, dict) or measured.keys() != current.keys():
        return False
    areas, files = measured["duplication"], measured["loose_literals"]
    return (all(type(measured[key]) is int for key in ("version", PANIC_KEY))
            and isinstance(areas, dict) and set(current["duplication"]) <= areas.keys()
            and all(holds_counts(area, ("clones", "duplicated_lines")) for area in areas.values())
            and isinstance(files, dict) and all(holds_counts(counts) for counts in files.values())
            and holds_counts(measured["oversized_files"])
            and all(holds_counts(measured[key], current[key])
                    for key in (SWALLOWED_KEY, CENTRAL_OBJECT_KEY)))


def is_lowering(root: Path, sha: str) -> bool:
    """Whether `sha` changes the baseline file alone and only downward: a lowering by what it
    holds, whatever it is called."""
    changed = gate_worktree.git(root, "diff", "--name-only", f"{sha}^", sha, check=False)
    if changed.split() != [BASELINE_NAME]:
        return False
    before, after = baseline_at(root, f"{sha}^"), baseline_at(root, sha)
    try:
        changes = differences(before, after) + central_object_changes(before, after)
    except (KeyError, TypeError, AttributeError):
        return False  # ignored: a file this cannot compare is not one a lowering wrote
    return bool(changes) and all(change.direction == "IMPROVEMENT" for change in changes)


def lowerings_after(root: Path, commit: str) -> list[str]:
    """The lowerings on main since `commit`, newest first, which is the order to revert them in."""
    since = gate_worktree.git(root, "rev-list", "--first-parent", f"{commit}..origin/main")
    return [sha for sha in since.split() if is_lowering(root, sha)]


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
        if current is None:
            return None
        if not same_form(measured, current):
            return Lowering("failed", 0, reason="the recorded measurement has not the form of the file")
        if current["version"] != measured["version"]:
            return None
        changes = differences(current, measured) + central_object_changes(current, measured)
    except (OSError, ValueError, KeyError, TypeError, AttributeError) as error:
        return Lowering("failed", 0, reason=f"cannot compare with the baseline: {error!r}")
    entries = sum(change.direction == "IMPROVEMENT" for change in changes)
    if entries < len(changes):
        return Lowering("skipped", entries,
                        reason="the run measured above the file; a lowering raises nothing")
    if not entries:
        return None
    if not apply:
        return Lowering("planned", entries, reason="dry run; pass --lower-baseline or --apply")
    # The form of `check_quality.py --print-baseline`.
    content = json.dumps(measured, indent=2, sort_keys=True) + "\n"
    return publish(root, sha, content, entries, gh, scratch)
