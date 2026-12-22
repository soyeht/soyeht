#!/usr/bin/env python3
"""What the hosted check knows beside the gate's own steps (ADR 0092, amendment of 2026-12-22).

`.github/workflows/check-all.yml` builds and tests a pull request once per push, in parts that run at
the same time on Linux and on a Mac; the job `merge-gate` is green when all of them are. None reads the
text of the pull request. The steps that do read it run in the cheap Linux jobs
(`check_all.sh --pr-text only`), also when only the title, the body or the base branch changes. This
script gives those jobs what an event cannot tell them:

    hosted_gate.py plan [--base SHA] [--everything]
        prints `parts=JSON` and `engine-tests=ARGS`: the steps `check_all.sh --list` names for the
        change, each in one part (`PARTS`), which the part's job runs with `check_all.sh --only`, as
        `gate_remote.py` runs the two halves of the local gate. `--everything` plans every area,
        for a push to main that has no build cache to give to the pull requests.
    hosted_gate.py event --out FILE
        writes the event with the title, body and base the pull request has now: an event file
        holds the text of the moment the run was created, also in a rerun. Prints `base=SHA`.
    hosted_gate.py gate [--result RESULT]
        prints `gate=success|failure|waiting`, the state of `merge-gate` for this head. RESULT is
        the result of the job in this run; without it (an edit starts no gate) the state is that of
        the newest `merge-gate` check of the head commit. A green gate counts only when it covered
        every file the pull request changes against its base now (`uncovered`).

The last two read GITHUB_REPOSITORY and GITHUB_EVENT_PATH, ask the API through `gh` and run in a
checkout of the pull request's merge commit. The lines printed are for `$GITHUB_OUTPUT`.
"""

from __future__ import annotations

import argparse
import json
import os
import re
import subprocess
import sys
import tempfile
import time
from pathlib import Path

from gate_base import resolve_base
from gate_remote import engine_test_args
from gate_worktree import git
from post_merge_gate import gate_step_areas, plan_problem

ROOT = Path(__file__).resolve().parents[1]
# The name of the job in the workflow: the base commit the gate compared with is part of it, which
# is how a later run learns what the gate covered.
GATE_CHECK = re.compile(r"merge-gate \(base ([0-9a-f]{40})\)")
# The parts of the hosted gate and the areas of `check_all.sh` each runs. An area that no Linux part
# names (Swift, the Apple apps, the editor measurement, the Android app) runs on the Mac.
LINUX_PARTS = {
    "checks": ("always", "gate_scripts", "typescript"),
    "engine": ("engine", "protocol_vectors", "e2e", "timing"),
    "desktop": ("desktop", "android_core"),
}
MAC_PART = "mac"
LINUX_RUNNER, MAC_RUNNER = "ubuntu-24.04", "macos-26"
CHECK_ALL = ("bash", "scripts/check_all.sh", "--pr-text", "skip")
# A changed path that selects every code area (`gate_plan.forces_everything`).
EVERYTHING = "engine/Cargo.lock"
API_ATTEMPTS = 3
API_PAUSE_SECONDS = 5
SUCCESS, FAILURE, WAITING = "success", "failure", "waiting"


class HostedGateError(RuntimeError):
    """The state cannot be established: the job fails, and nothing counts as a pass."""


def api(path: str) -> list[dict]:
    """The pages of a GET request."""
    for attempt in range(1, API_ATTEMPTS + 1):
        result = subprocess.run(["gh", "api", "--paginate", "--slurp", path], capture_output=True, text=True)
        if result.returncode == 0:
            return json.loads(result.stdout)
        if attempt < API_ATTEMPTS:
            time.sleep(API_PAUSE_SECONDS)
    raise HostedGateError(f"GET {path} failed: {result.stderr.strip()}")


def live_event(event: dict, now: dict) -> dict:
    """`event` with the title, body and base that the pull request has `now`."""
    request = event["pull_request"]
    if now["head"]["sha"] != request["head"]["sha"]:
        raise HostedGateError("the pull request has a newer head; the run of that head decides")
    return {**event, "pull_request": {**request, **{key: now[key] for key in ("title", "body", "base")}}}


def newest_gate(checks: list[dict]) -> tuple[str, str | None]:
    """(state, base) of the newest `merge-gate` check of a commit. A run that an edit started skips
    the job, and says nothing; a gate that is queued, running or not created yet is `waiting`."""
    gates = [
        (check["id"], check, found[1])
        for check in checks
        if (check.get("app") or {}).get("slug") == "github-actions" and check["conclusion"] != "skipped"
        and (found := GATE_CHECK.fullmatch(check["name"]))
    ]
    if not gates:
        return WAITING, None
    _, check, base = max(gates, key=lambda gate: gate[0])
    if check["status"] != "completed":
        return WAITING, base
    return (SUCCESS if check["conclusion"] == SUCCESS else FAILURE), base


def uncovered(base: str, head: str, root: Path = ROOT) -> list[str]:
    """The files that the pull request changes against its base now and did not change against
    `base`, the one the gate compared with: the gate selected its steps without them. There are none
    while the base branch only moves, or when the branch below a stacked pull request lands; there
    are some when the pull request is retargeted to a branch that lacks the commits below it."""
    if subprocess.run(["git", "cat-file", "-e", f"{base}^{{commit}}"], cwd=root, capture_output=True).returncode:
        git(root, "fetch", "--quiet", "origin", base)
    merged = subprocess.run(["git", "merge-tree", "--write-tree", base, head], cwd=root, capture_output=True, text=True)
    if merged.returncode:
        raise HostedGateError(f"cannot rebuild what the gate compared with base {base}")
    names = ("diff", "--name-only", "--no-renames")
    then = git(root, *names, base, merged.stdout.split()[0]).splitlines()
    now = git(root, *names, "HEAD^1", "HEAD").splitlines()
    return sorted(set(now) - set(then))


def divide(areas: dict[str, str]) -> list[dict[str, str]]:
    """The parts that have a step to run, as the rows of the workflow's matrix. `areas` maps the id
    of each step of the run to its area; every step is in exactly one part."""
    part_of = {area: part for part, names in LINUX_PARTS.items() for area in names}
    steps: dict[str, list[str]] = {}
    for step_id, area in areas.items():
        steps.setdefault(part_of.get(area, MAC_PART), []).append(step_id)
    return [{"part": part, "runner": MAC_RUNNER if part == MAC_PART else LINUX_RUNNER, "steps": ",".join(ids)}
            for part, ids in steps.items()]


def plan(base: str | None, everything: bool, root: Path = ROOT) -> tuple[list[dict[str, str]], str]:
    """The parts of the fast tier for the checkout against `base`, and the engine crates to test."""
    base = resolve_base(root, base)
    with tempfile.TemporaryDirectory() as scratch:
        command = list(CHECK_ALL)
        if everything:
            changed = Path(scratch) / "changed.txt"
            changed.write_text(EVERYTHING + "\n")
            command = ["env", f"SOYEHT_GATE_FILES_FROM={changed}", *command]
        areas = gate_step_areas(root, command, "fast", None, base)
    problem = plan_problem(areas, None)
    if problem:
        raise HostedGateError(problem)
    return divide(areas), "" if everything else engine_test_args(root, base)


def gate_state(event: dict, result: str | None, repository: str, root: Path = ROOT) -> str:
    request = event.get("pull_request")
    if request is None:  # a push has no text and no other base
        return SUCCESS if result == SUCCESS else FAILURE
    head = request["head"]["sha"]
    if git(root, "rev-parse", "HEAD^2") != head:
        raise HostedGateError("the checkout is not the merge of this run's head; the run of the newer head decides")
    if result:
        state, base = SUCCESS if result == SUCCESS else FAILURE, request["base"]["sha"]
    else:
        pages = api(f"repos/{repository}/commits/{head}/check-runs?filter=all&per_page=100")
        state, base = newest_gate([check for page in pages for check in page["check_runs"]])
    if state != SUCCESS:
        return state
    missing = uncovered(base, head, root)
    if missing:
        print(f"hosted_gate: the gate compared this head with {base}, before the base branch changed, and did "
              f"not cover {len(missing)} of its files ({', '.join(missing[:5])}); push, or close and reopen the "
              "pull request, to run it again", file=sys.stderr)
        return FAILURE
    return SUCCESS


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    commands = parser.add_subparsers(dest="command", required=True)
    planner = commands.add_parser("plan")
    planner.add_argument("--base", help="full commit OID (default: merge-base of origin/main and HEAD)")
    planner.add_argument("--everything", action="store_true")
    commands.add_parser("event").add_argument("--out", type=Path, required=True)
    commands.add_parser("gate").add_argument("--result", help="the result of `merge-gate` in this run")
    arguments = parser.parse_args(argv)
    if arguments.command == "plan":
        parts, engine_tests = plan(arguments.base or None, arguments.everything)
        print(f"parts={json.dumps(parts)}\nengine-tests={engine_tests}")
        return 0
    event = json.loads(Path(os.environ["GITHUB_EVENT_PATH"]).read_text())
    repository = os.environ["GITHUB_REPOSITORY"]
    if arguments.command == "event":
        now = api(f"repos/{repository}/pulls/{event['pull_request']['number']}")[0]
        live = live_event(event, now)
        arguments.out.write_text(json.dumps(live))
        print(f"base={live['pull_request']['base']['sha']}")
    else:
        print(f"gate={gate_state(event, arguments.result, repository)}")
    return 0


if __name__ == "__main__":
    try:
        sys.exit(main())
    except (RuntimeError, KeyError, OSError, ValueError) as error:
        print(f"hosted_gate: {type(error).__name__}: {error}", file=sys.stderr)
        sys.exit(1)
