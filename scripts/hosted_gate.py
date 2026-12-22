#!/usr/bin/env python3
"""What the hosted check knows beside the gate's own steps (ADR 0092, amendment of 2026-12-22).

`.github/workflows/check-all.yml` builds and tests a pull request once per push, in the job
`merge-gate`, which reads no text of the pull request. The steps that do read it run in the cheap
Linux jobs (`check_all.sh --pr-text only`), also when only the title, the body or the base branch
changes. This script gives those jobs what an event cannot tell them:

    hosted_gate.py event --out FILE
        writes the event with the title, body and base the pull request has now: an event file
        holds the text of the moment the run was created, also in a rerun. Prints `base=SHA`, the
        first parent of the merge commit, and `digest=HEX` of that text and base.
    hosted_gate.py unchanged --digest HEX
        fails when the pull request no longer has the text and the base of that digest.
    hosted_gate.py gate [--result RESULT]
        prints `gate=success|failure|waiting`, the state of `merge-gate` for this head. RESULT is
        the result of the job in this run; without it (an edit starts no gate) the state is that of
        the newest `merge-gate` check of the head commit, which also overrules a RESULT when a
        later gate of the same head failed. A green gate counts only when it covered
        every file the pull request changes against its base now (`uncovered`).

All read GITHUB_REPOSITORY and GITHUB_EVENT_PATH and ask the API through `gh`, and run in a checkout
of the pull request's merge commit. The lines they print are for `$GITHUB_OUTPUT`.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import re
import subprocess
import sys
import time
from pathlib import Path

from gate_worktree import git

ROOT = Path(__file__).resolve().parents[1]
# The name of the job in the workflow: the base commit the gate compared with is part of it, which
# is how a later run learns what the gate covered.
GATE_CHECK = re.compile(r"merge-gate \(base ([0-9a-f]{40})\)")
NOT_STARTED = "9"  # after every time
API_ATTEMPTS = 3
API_PAUSE_SECONDS = 5
SUCCESS, FAILURE, WAITING = "success", "failure", "waiting"
RUN_AGAIN = "push, or close and reopen the pull request, to run it again"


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


def digest(event: dict) -> str:
    """What the text steps judged. The base is its branch: every edit changes the digest, and a commit
    on the base branch, which starts no run, does not."""
    request = event["pull_request"]
    return hashlib.sha256(json.dumps([request["title"], request["body"], request["base"]["ref"]]).encode()).hexdigest()


def merged_base(event: dict, root: Path = ROOT) -> str:
    """The commit of the base branch that the checkout merges the head into, for the steps to compare
    with. The base commit of the API is older while the base branch moves (GitHub refreshes it on a push
    or a retarget): against it, what other pull requests landed since would count as a change of this one.
    After a retarget GitHub makes the merge commit again; the one with the branch before is refused, and so
    is one with commits that the base branch no longer has."""
    head, base = (event["pull_request"][side] for side in ("head", "base"))
    if git(root, "rev-parse", "HEAD^2") != head["sha"]:
        raise HostedGateError("the checkout is not the merge of this run's head; the run of the newer head decides")
    merged = git(root, "rev-parse", "HEAD^1")
    for older, newer in ((base["sha"], merged), (merged, f"origin/{base['ref']}")):
        if subprocess.run(["git", "merge-base", "--is-ancestor", older, newer], cwd=root, capture_output=True).returncode:
            raise HostedGateError(
                f"the checkout is not the merge with {base['ref']} as it is now. After a retarget, run this job again; "
                f"if that branch was rewritten, that does not help: {RUN_AGAIN}")
    return merged


def newest_gate(checks: list[dict]) -> tuple[str, str | None]:
    """(state, base) of the newest `merge-gate` check of a commit. A run that an edit started skips
    the job, and says nothing; a gate that is queued, running or not created yet is `waiting`. The
    newest started last: when one job is run again, GitHub copies the other checks of its run, with
    new and higher ids but their old times."""
    gates = [
        (check["started_at"] or NOT_STARTED, check["id"], check, found[1])
        for check in checks
        if (check.get("app") or {}).get("slug") == "github-actions" and check["conclusion"] != "skipped"
        and (found := GATE_CHECK.fullmatch(check["name"]))
    ]
    if not gates:
        return WAITING, None
    _, _, check, base = max(gates, key=lambda gate: gate[:2])
    if check["status"] != "completed":
        return WAITING, base
    return (SUCCESS if check["conclusion"] == SUCCESS else FAILURE), base


def uncovered(base: str, head: str, root: Path = ROOT) -> list[str]:
    """The files that the pull request changes against its base now and did not change against
    `base`, the one the gate compared with: the gate selected its steps without them. There are none
    while the base branch only moves, or when the branch below a stacked pull request lands; there
    are some when the pull request is retargeted to a branch that lacks the commits below it."""
    if subprocess.run(["git", "cat-file", "-e", f"{base}^{{commit}}"], cwd=root, capture_output=True).returncode:
        try:
            git(root, "fetch", "--quiet", "origin", base)
        except RuntimeError as error:
            raise HostedGateError(f"cannot fetch {base}, the base the gate compared with ({error}); {RUN_AGAIN}") from error
    merged = subprocess.run(["git", "merge-tree", "--write-tree", base, head], cwd=root, capture_output=True, text=True)
    if merged.returncode:
        raise HostedGateError(f"cannot rebuild what the gate compared with base {base}; {RUN_AGAIN}")
    names = ("diff", "--name-only", "--no-renames")
    then = git(root, *names, base, merged.stdout.split()[0]).splitlines()
    now = git(root, *names, "HEAD^1", "HEAD").splitlines()
    return sorted(set(now) - set(then))


def gate_state(event: dict, result: str | None, repository: str, root: Path = ROOT) -> str:
    request = event.get("pull_request")
    if request is None:  # a push has no text and no other base
        return SUCCESS if result == SUCCESS else FAILURE
    head = request["head"]["sha"]
    if result and result != SUCCESS:
        return FAILURE
    pages = api(f"repos/{repository}/commits/{head}/check-runs?filter=all&per_page=100")
    state, base = newest_gate([check for page in pages for check in page["check_runs"]])
    if result and state != FAILURE:
        state, base = SUCCESS, request["base"]["sha"]
    if state == WAITING and base is None:
        print("hosted_gate: no merge-gate has started for this head commit. If none is about to (the head was "
              "pushed before the hosted check had this job, or while it conflicted with its base), nothing will end "
              f"this wait: {RUN_AGAIN}", file=sys.stderr)
    if state != SUCCESS:
        return state
    missing = uncovered(base, head, root)
    if missing:
        print(f"hosted_gate: the gate compared this head with {base}, before the base branch changed, and did "
              f"not cover {len(missing)} of its files ({', '.join(missing[:5])}); {RUN_AGAIN}", file=sys.stderr)
        return FAILURE
    return SUCCESS


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    commands = parser.add_subparsers(dest="command", required=True)
    commands.add_parser("event").add_argument("--out", type=Path, required=True)
    commands.add_parser("unchanged").add_argument("--digest", required=True)
    commands.add_parser("gate").add_argument("--result", help="the result of `merge-gate` in this run")
    arguments = parser.parse_args(argv)
    event = json.loads(Path(os.environ["GITHUB_EVENT_PATH"]).read_text())
    repository = os.environ["GITHUB_REPOSITORY"]
    try:
        if "pull_request" in event:
            live = live_event(event, api(f"repos/{repository}/pulls/{event['pull_request']['number']}")[0])
            if arguments.command == "unchanged" and digest(live) != arguments.digest:
                raise HostedGateError("the title, body or base changed while it was judged; the run of that edit decides")
            base = merged_base(live)
        if arguments.command == "gate":
            print(f"gate={gate_state(event, arguments.result, repository)}")
        elif arguments.command == "event":
            arguments.out.write_text(json.dumps(live))
            print(f"base={base}\ndigest={digest(live)}")
    except RuntimeError as error:
        print(f"hosted_gate: {error}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    try:
        sys.exit(main())
    except (RuntimeError, KeyError, OSError, ValueError) as error:
        print(f"hosted_gate: {type(error).__name__}: {error}", file=sys.stderr)
        sys.exit(1)
