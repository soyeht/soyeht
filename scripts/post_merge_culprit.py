"""The culprit search of a red main (ADR 0089): a binary search of the first-parent commits since
the last green main, probing each with only the failing step (`check_all.sh --only STEP`). It
starts with a control run: the same probe on the last green main itself, on today's host. A step
that fails there too is the host's or the environment's failure, and no commit is blamed. So is one
whose search ends at a commit that cannot reach the step (`can_be_culprit`). Any other commit the search
ends at is checked again before it is blamed (`recheck`): the commit before it still passes the step and
it still fails it.
"""

from __future__ import annotations

import json
import subprocess
from dataclasses import dataclass, field
from pathlib import Path
from typing import Callable

import gate_plan
import post_merge_hosts as hosts
from gate_worktree import clean_worktree, git
from post_merge_editor import EDITOR_STEP, lacks_measurement
from post_merge_gate import INFRASTRUCTURE_EXITS, run_gate, step_with_prerequisites
from post_merge_hosts import Load, Remote, WaitBudget, busy_after
from post_merge_records import parent_of

GOOD, BAD, SKIP = "good", "bad", "skip"


@dataclass
class Search:
    culprit: str | None
    candidates: list[str] = field(default_factory=list)
    probes: dict[str, str] = field(default_factory=dict)
    control: str = GOOD  # the probe of the last green main: BAD is the host's failure, SKIP unknown
    control_flaked: bool = False  # the control failed once and passed when run again
    cleared: bool = False  # `culprit` cannot reach the failing step, so nothing was run again
    suspect: str | None = None  # the commit the recheck did not confirm; `culprit` is None then
    recheck: dict[str, str] = field(default_factory=dict)  # the last runs, the commit before it first


def find_culprit(commits: list[str], probe: Callable[[str], str]) -> Search:
    """`commits` runs oldest to newest; the one before it is good and the last one is bad.

    Returns the first bad commit, or, when skipped commits hide it, the candidates.
    """
    probes: dict[str, str] = {}
    low, high = -1, len(commits) - 1  # commits[low] is good, commits[high] is bad
    skipped: set[int] = set()
    while high - low > 1:
        open_indexes = [i for i in range(low + 1, high) if i not in skipped]
        if not open_indexes:
            break
        middle = min(open_indexes, key=lambda i: abs(i - (low + high) / 2))
        result = probes[commits[middle]] = probe(commits[middle])
        if result == GOOD:
            low = middle
        elif result == BAD:
            high = middle
        else:
            skipped.add(middle)
    if high - low == 1:
        return Search(commits[high], [commits[high]], probes)
    return Search(None, commits[low + 1 : high + 1], probes)


def recheck(search: Search, parent: str, probe: Callable[[str], str]) -> None:
    """Before `search.culprit` is blamed, the step runs once more on `parent`, the commit before it, and,
    when it passes there, once more on the commit. Only a pass and then a failure confirm it: the runs
    that led here can be minutes old, and a host that broke and recovered in between, or a test that
    fails now and then, blames whatever commit it met. A run that says nothing (SKIP) leaves the commit
    a candidate, which nobody reverts."""
    suspect = search.culprit
    for commit, confirms in ((parent, GOOD), (suspect, BAD)):
        result = search.recheck[commit] = probe(commit)
        if result != confirms:
            search.culprit, search.suspect = None, suspect
            search.candidates = [suspect] if result == SKIP else []
            return


def supports_only(root: Path, sha: str) -> bool:
    result = subprocess.run(["git", "show", f"{sha}:scripts/check_all.sh"], cwd=root,
                            capture_output=True, text=True)
    return result.returncode == 0 and "--only" in result.stdout


def last_green(health: Path, since: str | None) -> str | None:
    green_file = health / "last_green.json"
    if since is None and green_file.exists():
        return json.loads(green_file.read_text())["sha"]
    return since


def search_range(root: Path, green: str | None, sha: str) -> list[str]:
    if green is None:
        return []
    return git(root, "rev-list", "--first-parent", "--reverse", f"{green}..{sha}", check=False).split()


def check_out(worktree: Path, commit: str, persistent: bool) -> bool:
    checkout = subprocess.run(
        ["git", "checkout", "--quiet", "--detach", *(["--force"] if persistent else []), commit],
        cwd=worktree, capture_output=True, text=True)
    if checkout.returncode:
        print(f"post_merge: cannot check out {commit[:12]}: {checkout.stderr.strip()}", flush=True)
    elif persistent:
        clean_worktree(worktree)
    return checkout.returncode == 0


def can_be_culprit(root: Path, worktree: Path, commit: str, area: str | None, persistent: bool) -> bool:
    """Whether the paths `commit` changed can select the `area` of the failing step, by this
    checkout's rules of the gate plan, applied to the workspaces and vector readers of the commit's own
    tree. A probe that failed on a commit that cannot is noise: the
    step ran the same code as on the commit before it. A commit that cannot be judged can be one."""
    parent = parent_of(root, commit)
    if parent is None or not check_out(worktree, commit, persistent):
        return True
    files = git(root, "diff", "--name-only", "--no-renames", "-z", parent, commit).split("\0")
    return gate_plan.can_break(area, [path for path in files if path], worktree)


def locate_culprit(root: Path, worktree: Path, green: str, commits: list[str], step: str,
                   command: list[str], scratch: Path, remote: Remote | None = None,
                   persistent: bool = False, measure: Callable[[], Load | None] | None = None,
                   budget: WaitBudget | None = None,
                   can_be: Callable[[str], bool] = lambda commit: True) -> Search:
    """The control run first: `step` on `green`, the last green main, with the probe every commit
    gets, and once more when it fails: a flake on the green commit must not hide a real regression,
    so the host is blamed only for a failure that repeats. Only when it passes there does the search over `commits` (oldest to newest, the newest
    being the failing head) run, and only then may it name a culprit. A control that fails is the
    host's failure and one that cannot run is unknown: neither blames a commit.

    `measure` (a timing step) reads the load of the host the probes run on: a probe waits for it
    to be quiet, and one that fails on a host that is (or turned) busy is skipped, so a busy host
    never blames a commit; one that passes is good wherever it ran.

    `can_be` says whether the commit the search ends at can be the culprit: one that cannot is `cleared`
    with no further run, and any other goes through `recheck`."""
    probe = probe_of(root, worktree, step, command, scratch, remote, persistent, measure, budget)
    control = probe(green)
    flaked = False
    if control == BAD:  # one rerun, as the head had: the host's failure is one that repeats
        control = probe(green)
        flaked = control == GOOD
    if control != GOOD:
        return Search(None, [], {green: control}, control)
    search = find_culprit(commits, probe)
    search.control_flaked = flaked
    if search.culprit:
        search.cleared = not can_be(search.culprit)
        if not search.cleared:
            recheck(search, [green, *commits][commits.index(search.culprit)], probe)
    return search


def probe_of(root: Path, worktree: Path, step: str, command: list[str], scratch: Path,
             remote: Remote | None, persistent: bool, measure: Callable[[], Load | None] | None,
             budget: WaitBudget | None) -> Callable[[str], str]:
    selection = step_with_prerequisites(step)
    # The probes of the editor check run older commits with the report of the newest one: a commit
    # whose editor files differ fails as stale, which says nothing about its latency.
    probe_log = scratch / "probe.log" if step == EDITOR_STEP else None

    def probe(commit: str) -> str:
        if not check_out(worktree, commit, persistent) or not supports_only(root, commit):
            return SKIP
        if probe_log:
            probe_log.unlink(missing_ok=True)
        waited_busy = False
        if measure:  # a timing step waits for a quiet host, but is probed on a busy one too
            load = hosts.wait_until_quiet(measure, budget or WaitBudget())
            waited_busy = load is not None and load.busy()
        code = run_gate(worktree, parent_of(root, commit), selection, probe_log, scratch / "probe.json",
                        command, remote)
        print(f"post_merge: {commit[:12]} step {selection}: exit {code}", flush=True)
        if code in INFRASTRUCTURE_EXITS or (code and probe_log and lacks_measurement(probe_log)):
            return SKIP
        # Load only slows a step: a pass is sound evidence on any host, a failure on a busy one is not.
        if code and measure and (waited_busy or busy_after(measure) is not None):
            return SKIP
        return GOOD if code == 0 else BAD

    return probe
