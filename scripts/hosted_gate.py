#!/usr/bin/env python3
"""What the hosted check knows beside the gate's own steps (ADR 0092, amendment of 2026-12-22).

`.github/workflows/check-all.yml` builds and tests a pull request once per push, in parts that run at
the same time on Linux and on a Mac; the job `merge-gate` is green when all of them are. None reads the
text of the pull request. The steps that do read it run in the cheap Linux jobs
(`check_all.sh --pr-text only`), also when only the title, the body or the base branch changes. This
script gives those jobs what an event cannot tell them:

    hosted_gate.py plan [--merge | --fill-caches] [--mac-only]
        prints `parts=JSON`, `engine-tests=ARGS`, `day=DATE` and `base=SHA`: the steps `check_all.sh --list` names
        for the change, each in one part (`LINUX_PARTS`), which the part's job runs with
        `check_all.sh --only`, as `gate_remote.py` runs the two halves of the local gate. A change of
        engine code that differs on macOS repeats `MAC_ENGINE_STEPS` on the Mac. For an Apple area that the
        change selects, the parts also have its steps of the full tier (`FULL_ON_MAC`), and not the fast ones
        that stand in for them. The steps that this leaves to the full tier are named on stderr, with
        why. `--mac-only`, for a pull request into another branch than main, keeps the Mac parts of a change
        of Swift code and drops every other part. A part that
        compiles Rust has the prefix of its build cache; the day ends the key. `--merge` says that the
        checkout is the merge commit of a pull request: `base` is then what it merges into, for the parts to
        compare with (`merges_into`), and is empty otherwise. `--fill-caches`, for a
        push to main, plans every area when main has no cache of the day for one of the parts: only
        main saves caches, and the pull requests restore them.
    hosted_gate.py parts [--run ID] [--out FILE]
        prints what became of each part of this run (or of run ID, for a person): it passed, a step failed,
        it was stopped, or no runner ever took it. The last three need a different answer. FILE gets
        `untested=true` when no part failed and one never ran: such a run is no verdict on the change.
    hosted_gate.py event --out FILE
        writes the event with the title, body and base the pull request has now: an event file
        holds the text of the moment the run was created, also in a rerun. Prints `base=SHA`, the
        first parent of the merge commit, and `digest=HEX` of that text and base.
    hosted_gate.py unchanged --digest HEX
        fails when the pull request no longer has the text and the base of that digest.
    hosted_gate.py gate [--result RESULT --base SHA]
        prints `gate=success|failure|waiting`, the state of `merge-gate` for this head. RESULT is
        the result of the job in this run; without it (the run starts no gate) the state is that of
        the newest `merge-gate` check of the head commit, which also overrules a RESULT when a
        later gate of the same head failed. A green gate counts only when it covered
        every file the pull request changes against its base now (`uncovered`).

`plan` needs the checkout, and the API for `--fill-caches`; `parts` needs only the API. The others read GITHUB_REPOSITORY and
GITHUB_EVENT_PATH, ask the API through `gh` and run in a checkout of the pull request's merge commit.
The lines printed are for `$GITHUB_OUTPUT`.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import re
import subprocess
import sys
import tempfile
import time
from datetime import UTC, datetime
from pathlib import Path

from gate_base import resolve_base
from gate_plan import build_plan, differs_on_macos
from gate_remote import engine_test_args
from gate_worktree import git
from post_merge_gate import gate_step_areas, plan_problem
from post_merge_hosts import MAC_ENGINE_CHECKS

ROOT = Path(__file__).resolve().parents[1]
# The name of the job in the workflow: the base commit the gate compared with is part of it, which
# is how a later run learns what the gate covered.
GATE_CHECK = re.compile(r"merge-gate \(base ([0-9a-f]{40})\)")
# The parts of the hosted gate and the areas of `check_all.sh` each runs. An area that no part names (the
# shared Swift package and its tests, and a new area until it is placed) runs in the part `mac`.
LINUX_PARTS = {
    "checks": ("always", "gate_scripts", "typescript"),
    "engine": ("engine", "protocol_vectors", "e2e", "timing"),
    "desktop": ("desktop", "android_core"),
}
MAC_PART = "mac"
# On a Mac of its own. It builds no engine and shares nothing with the Swift tests, so side by side the two
# take the runners for as long and answer sooner; a change of an app alone needs only this one.
MAC_PARTS = {"mac-apps": ("swift_format", "watch_app", "dictation", "mac_app", "ios_app")}
# The areas whose `full` steps run here before the merge. The local gate leaves them to the run after it.
FULL_ON_MAC = ("swift", "dictation", "mac_app", "ios_app")
# A fast step that stands in for a full one is named `<full id>-changed`, `-fast` or `-build`.
STAND_IN = re.compile(r"^(?P<full>.+)-(?:changed|fast|build)$")
# The areas that a hosted runner cannot run, and why.
NEVER_HOSTED = {
    "editor_perf": "the editor is measured on a VM of the owner",
    "android_app": "the runner has not the NDK, the JDK and the Rust targets that check_android.sh asks for",
}
# Run on the Mac as well when the change holds engine code that differs there (`gate_plan.MACOS_ENGINE`).
# Linux runs them too: it is what compiles the other side of each `cfg`. The end-to-end suites and the TCC
# guard around them run on Linux only, where the guard has nothing to check; the Mac-only run on main
# (`post_merge_mac.py`) has them.
MAC_ENGINE_STEPS = (*MAC_ENGINE_CHECKS, "engine:test-changed")
CACHED_PARTS = ("engine", "desktop", MAC_PART)
# What the compiled dependencies, most of a build cache, are a function of.
CACHE_INPUTS = ("rust-toolchain.toml", "engine/Cargo.lock", "apps/desktop/Cargo.lock", "apps/android/Cargo.lock")
LINUX_RUNNER, MAC_RUNNER = "ubuntu-24.04", "macos-26"
CHECK_ALL = ("bash", "scripts/check_all.sh", "--pr-text", "skip")
# A changed path that selects every code area (`gate_plan.forces_everything`).
EVERYTHING = "engine/Cargo.lock"
NOT_STARTED = "9"  # after every time
API_ATTEMPTS = 3
API_PAUSE_SECONDS = 5
SUCCESS, FAILURE, WAITING = "success", "failure", "waiting"
# As the workflow names the job of a part, and the step of it that runs check_all.sh.
PART_JOB, GATE_STEP = re.compile(r"gate [a-z-]+"), "Gate"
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


def merges_into(root: Path = ROOT) -> str:
    """The first parent of the merge commit that is checked out: main, or the branch below a stacked pull
    request, as the merge has it. The ratchets and the choice of steps compare with this. The base commit of
    the event can be older, and what landed since would count as growth and as changed files of this one."""
    parents = git(root, "rev-list", "--parents", "-n", "1", "HEAD").split()[1:]
    if len(parents) != 2:
        raise HostedGateError("the checkout is not the merge commit of a pull request")
    return parents[0]


def merged_base(event: dict, root: Path = ROOT) -> str:
    """The commit of the base branch that the checkout merges the head into, for the steps to compare
    with. The base commit of the API is older while the base branch moves (GitHub refreshes it on a push
    or a retarget): against it, what other pull requests landed since would count as a change of this one.
    After a retarget GitHub makes the merge commit again; the one with the branch before is refused, and so
    is one with commits that the base branch no longer has."""
    head, base = (event["pull_request"][side] for side in ("head", "base"))
    if git(root, "rev-parse", "HEAD^2") != head["sha"]:
        raise HostedGateError("the checkout is not the merge of this run's head; the run of the newer head decides")
    merged = merges_into(root)
    for older, newer in ((base["sha"], merged), (merged, f"origin/{base['ref']}")):
        if subprocess.run(["git", "merge-base", "--is-ancestor", older, newer], cwd=root, capture_output=True).returncode:
            raise HostedGateError(
                f"the checkout is not the merge with {base['ref']} as it is now. After a retarget, run this job again; "
                f"if that branch was rewritten, that does not help: {RUN_AGAIN}")
    return merged


def newest_gate(checks: list[dict]) -> tuple[str, str | None]:
    """(state, base) of the newest `merge-gate` check of a commit. A run that starts no gate skips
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


def divide(areas: dict[str, str], macos_engine: bool = False) -> list[dict[str, str]]:
    """The parts that have a step to run, as the rows of the workflow's matrix. `areas` maps the id
    of each step of the run to its area; every step is in exactly one part, and with `macos_engine`
    the Mac repeats `MAC_ENGINE_STEPS`."""
    part_of = {area: part for part, names in {**LINUX_PARTS, **MAC_PARTS}.items() for area in names}
    steps: dict[str, list[str]] = {}
    for step_id, area in areas.items():
        steps.setdefault(part_of.get(area, MAC_PART), []).append(step_id)
    if macos_engine:
        steps.setdefault(MAC_PART, []).extend(MAC_ENGINE_STEPS)
    return [{"part": part, "runner": runner(part), "steps": ",".join(ids)} for part, ids in steps.items()]


def runner(part: str) -> str:
    return LINUX_RUNNER if part in LINUX_PARTS else MAC_RUNNER


def cache_prefix(part: str, root: Path = ROOT) -> str:
    """The key of a part's build cache without its day, or nothing for a part that has none."""
    if part not in CACHED_PARTS:
        return ""
    inputs = hashlib.sha256(b"".join((root / path).read_bytes() for path in CACHE_INPUTS))
    return f"gate-{part}-{runner(part)}-{inputs.hexdigest()[:16]}-"


def lacks_a_cache(day: str, repository: str) -> bool:
    """Whether main has no build cache of `day` for one of the parts that have one."""
    pages = api(f"repos/{repository}/actions/caches?ref=refs/heads/main&key=gate-&per_page=100")
    present = {cache["key"] for page in pages for cache in page["actions_caches"]}
    return any(cache_prefix(part) + day not in present for part in CACHED_PARTS)


def plan(base: str | None, everything: bool, root: Path = ROOT, mac_only: bool = False) -> tuple[list[dict[str, str]], str]:
    """The parts for the checkout against `base`, and the engine crates to test: the fast tier, with the full
    steps of the Apple areas that the change selects in the place of their stand-ins. A run that fills the
    caches of main has no use for those."""
    base = resolve_base(root, base)
    with tempfile.TemporaryDirectory() as scratch:
        command = list(CHECK_ALL)
        if everything:
            changed = Path(scratch) / "changed.txt"
            changed.write_text(EVERYTHING + "\n")
            command = ["env", f"SOYEHT_GATE_FILES_FROM={changed}", *command]
        fast, full = (listed_steps(root, command, tier, base) for tier in ("fast", "full"))
    if everything:
        return divide(fast, macos_engine=True), ""
    selected = build_plan(base, None)
    swift = {step_id: area for step_id, area in full.items() if area in FULL_ON_MAC and area in selected.areas}
    replaced = {step_id for step_id in fast if (name := STAND_IN.match(step_id)) and name["full"] in swift}
    steps = {step_id: area for step_id, area in {**fast, **swift}.items()
             if step_id not in replaced and area not in NEVER_HOSTED}
    print("\n".join(left_to_the_full_tier(full, steps, selected.areas)), file=sys.stderr)
    if mac_only:
        print("hosted_gate: the base is not main: only the Mac parts of a change of Swift code run", file=sys.stderr)
        return [row for row in divide(steps) if swift and row["part"] not in LINUX_PARTS], ""
    return divide(steps, any(map(differs_on_macos, selected.files))), engine_test_args(root, base)


def listed_steps(root: Path, command: list[str], tier: str, base: str) -> dict[str, str]:
    """{step id: area} of the steps the gate lists for the tier; a list that is missing or empty is an error."""
    areas = gate_step_areas(root, command, tier, None, base)
    if problem := plan_problem(areas, None):
        raise HostedGateError(problem)
    return areas


def left_to_the_full_tier(full: dict[str, str], steps: dict[str, str], selected: tuple[str, ...]) -> list[str]:
    """One line for each reason why a step of the full tier is not in this run, so that none is left out in silence."""
    reasons: dict[str, list[str]] = {}
    for step_id, area in full.items():
        if step_id not in steps:
            reason = NEVER_HOSTED.get(area) or (
                "it runs on main after the merge" if area in selected else "the change selects no such area")
            reasons.setdefault(reason, []).append(step_id)
    return [f"hosted_gate: left to the full tier, because {reason}: {', '.join(ids)}" for reason, ids in reasons.items()]


def part_outcome(job: dict, another_failed: bool = False) -> str:
    """What became of the job of a part, in words that say what to do about it."""
    conclusion = job["conclusion"]
    if conclusion is None:
        return f"has not ended ({job['status']})"
    if conclusion == SUCCESS:
        return "passed"
    if not job["runner_id"] and another_failed:
        return f"never ran: it was still waiting for a runner when another part failed ({conclusion}). Fix that one first"
    if not job["runner_id"]:
        return (f"never ran: no runner took it ({conclusion}). Nothing was tested; `gh run rerun {job['run_id']} --failed` "
                "asks for a runner again")
    failed = [step["name"] for step in job["steps"] if step["conclusion"] == FAILURE]
    if failed == [GATE_STEP]:
        # Not `gh run view --log-failed`, which refuses while another job of the run goes on.
        return (f"FAILED in a step of the gate: `gh api repos/{{owner}}/{{repo}}/actions/jobs/{job['id']}/logs | "
                "grep -E 'FAILED|✘| error: '` names it")
    if failed:
        return f"FAILED outside the gate's steps, at {', '.join(failed)}: the runner's fault or the workflow's"
    return f"was stopped ({conclusion}) before it ended, by the failure of another part, a newer push or a time limit"


def report_parts(jobs: list[dict]) -> tuple[list[str], bool]:
    """A line for each part, and whether the run says nothing about the change: no part failed and one never ran."""
    parts = [job for job in jobs if PART_JOB.fullmatch(job["name"])]
    failed = any(job["conclusion"] in (FAILURE, "timed_out") and job["runner_id"] for job in parts)
    never_ran = any(job["conclusion"] not in (None, SUCCESS, "skipped") and not job["runner_id"] for job in parts)
    return [f"{job['name']}: {part_outcome(job, failed)}" for job in parts], never_ran and not failed


def gate_state(event: dict, result: str | None, repository: str, root: Path = ROOT,
               compared: str | None = None) -> str:
    """The state of the gate of this head: of the `result` of `merge-gate` in this run, which `compared` it with
    that commit (the `base` of the plan), or of the newest check, whose name says with which."""
    request = event.get("pull_request")
    if request is None:  # a push has no text and no other base
        return SUCCESS if result == SUCCESS else FAILURE
    head = request["head"]["sha"]
    if result and result != SUCCESS:
        return FAILURE
    pages = api(f"repos/{repository}/commits/{head}/check-runs?filter=all&per_page=100")
    state, base = newest_gate([check for page in pages for check in page["check_runs"]])
    if result and state != FAILURE:
        if not compared:  # the event's base commit is another one: it can be older
            raise HostedGateError("a gate that passed needs --base, the commit it compared with")
        state, base = SUCCESS, compared
    if state == WAITING and base is None:
        if (branch := request["base"]["ref"]) != "main":
            print(f"hosted_gate: the base of this pull request is {branch}. The gate starts when it is main.", file=sys.stderr)
            return state
        print("hosted_gate: no merge-gate has started for this head commit. If none is about to (the head was "
              "pushed before the hosted check had this job, or while it conflicted with its base), nothing will end "
              f"this wait: {RUN_AGAIN}. If no runner took a part of its gate, run that one again: "
              "`parts-outcome` of that run has the command", file=sys.stderr)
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
    planner = commands.add_parser("plan")
    checkout = planner.add_mutually_exclusive_group()
    checkout.add_argument("--merge", action="store_true", help="the checkout is the merge commit of a pull request")
    checkout.add_argument("--fill-caches", action="store_true")
    planner.add_argument("--mac-only", action="store_true", help="only the Mac parts, and only for Swift code")
    reporter = commands.add_parser("parts")
    reporter.add_argument("--run", default=os.environ.get("GITHUB_RUN_ID"), help="the run (default: this one)")
    reporter.add_argument("--out", type=Path, help="the file that gets `untested`")
    commands.add_parser("event").add_argument("--out", type=Path, required=True)
    commands.add_parser("unchanged").add_argument("--digest", required=True)
    gate = commands.add_parser("gate")
    gate.add_argument("--result", help="the result of `merge-gate` in this run")
    gate.add_argument("--base", help="with --result: the commit that gate compared with, as the plan printed it")
    arguments = parser.parse_args(argv)
    if arguments.command == "plan":
        day = datetime.now(UTC).date().isoformat()
        everything = arguments.fill_caches and lacks_a_cache(day, os.environ["GITHUB_REPOSITORY"])
        base = merges_into() if arguments.merge else None
        parts, engine_tests = plan(base, everything, mac_only=arguments.mac_only)
        parts = [{**row, "cache": cache_prefix(row["part"])} for row in parts]
        print(f"parts={json.dumps(parts)}\nengine-tests={engine_tests}\nday={day}\nbase={base or ''}")
        return 0
    if arguments.command == "parts":
        # `gh` fills in the repository of the checkout for a person; the newest attempt is the default.
        repository = os.environ.get("GITHUB_REPOSITORY", "{owner}/{repo}")
        pages = api(f"repos/{repository}/actions/runs/{arguments.run}/jobs?per_page=100")
        lines, untested = report_parts([job for page in pages for job in page["jobs"]])
        if untested:
            lines.append(f"No verdict: a part never ran and none failed. Run it again: gh run rerun {arguments.run} --failed")
        print("\n".join(lines))
        if arguments.out:
            with arguments.out.open("a") as out:
                out.write(f"untested={str(untested).lower()}\n")
        return 0
    event = json.loads(Path(os.environ["GITHUB_EVENT_PATH"]).read_text())
    repository = os.environ["GITHUB_REPOSITORY"]
    try:
        if "pull_request" in event:
            live = live_event(event, api(f"repos/{repository}/pulls/{event['pull_request']['number']}")[0])
            if arguments.command == "unchanged" and digest(live) != arguments.digest:
                raise HostedGateError("the title, body or base changed while it was judged; the run of that edit decides")
            base = merged_base(live)
        if arguments.command == "gate":
            print(f"gate={gate_state(event, arguments.result, repository, compared=arguments.base)}")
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
