"""Functions that several landings together took over the length ratchet (ADR 0092, fourth amendment).

Each pull request compares its functions with the main it started from, so two of them can lengthen the same
function within the limit and pass it on main. A post-merge run compares its commit with the last green main,
whichever landing of the batch it checks. What it finds is a report and not a failure: the record names the
commits, nothing is reverted, and `long_functions.json` in the health directory keeps it in every report until
the function is short enough again.
"""

from __future__ import annotations

import json
import os
import subprocess
from contextlib import contextmanager
from pathlib import Path
from typing import Iterator

from gate_worktree import git
from hardening_gate import (LONG_FUNCTION_LINES, SOURCE_SUFFIXES, Function, grown_functions, is_generated,
                            source_functions)
from post_merge_culprit import search_range
from post_merge_records import commit_info, parent_of, write_json

LEDGER_FILE = "long_functions.json"
REPORT_ENV = "SOYEHT_GATE_LENGTHS_REPORT"


@contextmanager
def lengths_reported() -> Iterator[None]:
    """The gate's own length step compares with one parent, so it sees an excess only when the landing that
    made it is the newest. It reports there and does not fail: the outcome must not depend on the batch."""
    before = os.environ.get(REPORT_ENV)
    os.environ[REPORT_ENV] = "1"
    try:
        yield
    finally:
        if before is None:
            del os.environ[REPORT_ENV]
        else:
            os.environ[REPORT_ENV] = before


def functions_at(root: Path, commit: str, path: str) -> list[Function]:
    shown = subprocess.run(["git", "show", f"{commit}:{path}"], cwd=root, capture_output=True)
    source = shown.stdout.decode(errors="replace")
    return [] if shown.returncode or is_generated(path, source) else source_functions(path, source)


def length_at(root: Path, commit: str | None, path: str, name: str) -> int:
    found = functions_at(root, commit, path) if commit else []
    return max((function.lines for function in found if function.name == name), default=0)


def growth(root: Path, commits: list[str], path: str, name: str) -> list[dict]:
    """The landings that made the function longer, oldest first."""
    steps = [(commit, length_at(root, parent_of(root, commit), path, name), length_at(root, commit, path, name))
             for commit in commits]
    return [{**commit_info(root, commit), "before": before, "after": after}
            for commit, before, after in steps if after > before]


def grown_since(root: Path, green: str, head: str) -> list[dict]:
    commits = search_range(root, green, head)
    if not commits:  # nothing landed, or `green` is no ancestor to compare with
        return []
    changed = git(root, "diff", "--name-only", "--no-renames", green, head).splitlines()
    paths = [path for path in changed if Path(path).suffix in SOURCE_SUFFIXES]
    grown = grown_functions([function for path in paths for function in functions_at(root, green, path)],
                            [function for path in paths for function in functions_at(root, head, path)])
    return [{"path": function.path, "name": function.name, "lines": function.lines,
             "limit": max(before, LONG_FUNCTION_LINES),
             "commits": growth(root, commits, function.path, function.name)} for function, before in grown]


def still_long(root: Path, health: Path, head: str) -> list[dict]:
    """What earlier runs found and no commit has shortened yet."""
    try:
        known = json.loads((health / LEDGER_FILE).read_text())["functions"]
    except FileNotFoundError:
        return []
    now = [{**entry, "lines": length_at(root, head, entry["path"], entry["name"])} for entry in known]
    return [entry for entry in now if entry["lines"] > entry["limit"]]


def long_functions(root: Path, health: Path, green: str | None, head: str) -> list[dict]:
    found = {(entry["path"], entry["name"]): entry for entry in still_long(root, health, head)}
    for entry in grown_since(root, green, head) if green else []:
        known = found.setdefault((entry["path"], entry["name"]), entry)
        seen = {commit["sha"] for commit in known["commits"]}
        known["commits"] = known["commits"] + [c for c in entry["commits"] if c["sha"] not in seen]
    write_json(health / LEDGER_FILE, {"sha": head, "functions": list(found.values())})
    return list(found.values())
