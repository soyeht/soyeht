"""The functions of main over the length limit, however they came there (ADR 0092, fourth amendment).

A pull request compares its functions with the main it started from, so two of them can lengthen the same
function within the limit and pass it together. After a merge that is a report and not a failure: the gate runs
with `--merged`, its length step prints and passes, and the post-merge run lists every function that is over the
limit, with the landings that made it longer.

The list is taken from the commit itself. It compares with no earlier commit, and remembers nothing, so an entry
goes only when the function is short enough. `long_functions.json` in the health directory holds the list of
the newest main that was checked, for the watch and the plan to print.
"""

from __future__ import annotations

import json
import subprocess
from pathlib import Path

from gate_worktree import git
from generated_outputs import is_generated
from hardening_gate import LONG_FUNCTION_LINES, CommitTree, Function, metrics, source_functions
from post_merge_records import commit_info, write_json

LIST_FILE = "long_functions.json"
# How many landings an entry names: the newest that made the function longer.
LANDINGS_NAMED = 5


def same_name(functions: list[Function], path: str, name: str) -> list[Function]:
    """In the order of the file: two functions of one name are told apart by their place."""
    return sorted((f for f in functions if (f.path, f.name) == (path, name)), key=lambda f: f.first_line)


def landings(root: Path, head: str, path: str, name: str, place: int) -> list[dict]:
    """The newest landings that made the function longer, oldest first; the first of a file has `before` 0."""

    def length(commit: str) -> int:
        shown = subprocess.run(["git", "show", f"{commit}:{path}"], cwd=root, capture_output=True)
        source = "" if shown.returncode else shown.stdout.decode(errors="replace")
        # As `metrics` reads a file. The place can be another function's where the file had others of the name.
        found = same_name([] if is_generated(path, source) else source_functions(path, source), path, name)
        return found[place].lines if place < len(found) else 0

    commits = git(root, "log", "--first-parent", "--format=%H", head, "--", path).split()
    grown: list[dict] = []
    after = length(head)
    for commit, older in zip(commits, [*commits[1:], None]):
        before = length(older) if older else 0
        if after > before:
            grown.insert(0, {**commit_info(root, commit), "before": before, "after": after})
        if len(grown) == LANDINGS_NAMED:
            break
        after = before
    return grown


def long_functions(root: Path, head: str) -> list[dict]:
    functions = list(metrics(CommitTree(head, root)).functions)
    entries = []
    for function in functions:
        if function.lines > LONG_FUNCTION_LINES:
            place = same_name(functions, function.path, function.name).index(function)
            entries.append({"path": function.path, "line": function.first_line, "name": function.name,
                            "lines": function.lines,
                            "landings": landings(root, head, function.path, function.name, place)})
    return entries


def keep_list(root: Path, health: Path, head: str, entries: list[dict]) -> None:
    """Replace the list, unless this run checked an older commit than the one the list is of."""
    try:
        listed = json.loads((health / LIST_FILE).read_text())["sha"]
    except (OSError, ValueError, KeyError):
        listed = head  # no list, or none that can be read
    if git(root, "merge-base", head, listed, check=False) == head != listed:
        return
    write_json(health / LIST_FILE, {"sha": head, "limit": LONG_FUNCTION_LINES, "functions": entries})


def list_lines(health: Path) -> list[str]:
    """The list as text. A list that is missing is said: it must not read as an empty one."""
    try:
        listed = json.loads((health / LIST_FILE).read_text())
        lines = []
        for entry in listed["functions"]:
            lines.append(f"NOTE: main has a function to split at {listed['sha'][:12]} (reported, main is not red for "
                         f"it): {entry['path']}:{entry['line']} {entry['name']} has {entry['lines']} lines, limit "
                         f"{listed['limit']}")
            lines += [f"  {landing['before']} -> {landing['after']} lines: {landing['sha'][:12]} {landing['subject']}"
                      for landing in entry["landings"]]
        return lines
    except (OSError, ValueError, KeyError) as error:
        return [f"NOTE: the functions of main over the length limit are unknown: no readable {LIST_FILE} "
                f"({type(error).__name__}); the next post-merge run writes it"]
