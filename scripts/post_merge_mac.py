"""The Mac-only run of `post_merge.py --mac` (ADR 0092, third amendment of 2026-12-22): the steps of the
full gate that `--remote` sends to the Linux host although macOS can answer them differently.

It runs the end-to-end suites with the TCC guard around them, and the engine's lint, build and tests
(`mac_steps`), on this Mac, from the commit's own `check_all.sh`. A step that fails does not hide the ones
after it: they run too, except those that read what the failed step makes. Nothing is run again to call it a
flake: a second run of the guard alone would compare nothing, and pass.

The run is about the machine as much as about a commit, so it says what failed and where the log is, and no
more. It writes `<health-dir>/mac.json` (the newest run) and `<health-dir>/mac/<time>.<sha>.json` and `.log`
(every run), and never `latest.json`, `last_green.json`, `flakes.json` or the record of a commit, from which
`main_watch.py` searches a culprit and reverts.
"""

from __future__ import annotations

import json
import re
import sys
import time
from pathlib import Path

import post_merge_hosts as hosts
from gate_worktree import InfrastructureError, checked_out, git
from post_merge_gate import (INFRASTRUCTURE_EXITS, PREREQUISITES, REMOTE_PREREQUISITES, failing_step,
                             gate_step_areas, local_steps_of, run_gate)
from post_merge_investigate import run_unrun_steps
from post_merge_records import commit_info, parent_of, write_json

# Its own lock, scratch worktrees and kept worktree: it runs for an hour, and the run after a merge neither
# waits for it nor removes its files.
LOCK_FILE = "mac_run.lock"
MAC_WORKTREE_PREFIX = "soyeht-mac-run-"
MAC_WORKTREE_SUFFIX = "-mac"
RESULT_FILE = "mac.json"
RUNS_DIRECTORY = "mac"
SUITES_AREA = "e2e"
ENGINE_STEPS = (*hosts.MAC_ENGINE_CHECKS, "engine:test")
# `tcc_guard.py` passes when it may not read one of its two sources, or both, and says so in one line each.
GUARD_SKIPPED = re.compile(r"^tcc_guard: .* (record|request) check skipped$", re.MULTILINE)
GUARD_SOURCES = {"record", "request"}
# No step failed, and the guard read nothing: nobody knows whether the suites asked for a permission.
UNGUARDED = "unguarded"
UNGUARDED_EXIT = 3


def on_a_mac() -> bool:
    return sys.platform == "darwin"


def mac_steps(areas: dict[str, str]) -> dict[str, str]:
    """The steps of this run among those of the full tier, with their areas, in the gate's order."""
    missing = [step for step in ENGINE_STEPS if step not in areas]
    if missing or SUITES_AREA not in areas.values():
        raise InfrastructureError(f"the gate has no step {', '.join(missing) or 'of the area ' + SUITES_AREA}")
    return {step: area for step, area in areas.items() if area == SUITES_AREA or step in ENGINE_STEPS}


def without_dependents(areas: dict[str, str], failed: str) -> dict[str, str]:
    """`areas` without the steps that read what `failed` makes: a build that failed leaves the programs
    of an earlier commit in a kept worktree, and a suite must not be judged by those. Only the direct ones:
    no step reads what a dependent of another makes, today."""
    return {step: area for step, area in areas.items()
            if failed not in (*PREREQUISITES.get(step, ()), REMOTE_PREREQUISITES.get(step))}


def run_steps(worktree: Path, base: str | None, record: dict, scratch: Path, command: list[str]) -> None:
    """Run every step of the Mac and write in the record what passed, failed and was not run."""
    log = Path(record["log"])
    listed = gate_step_areas(worktree, command)
    if listed is None:
        raise InfrastructureError("the gate cannot list its steps")
    wanted = runnable = mac_steps(listed)
    timings = scratch / "mac.json"
    code = run_gate(worktree, base, ",".join(wanted), log, timings, command)
    record["steps"] = local_steps_of(timings)
    step, failed = failing_step(log, timings), record["failed_steps"]
    while code:
        if code in INFRASTRUCTURE_EXITS or step is None or step in failed:
            if not failed:
                raise InfrastructureError(f"the gate could not run (exit {code}); see {log}")
            record["note"] = f"the steps after {failed[-1]} could not run (exit {code})"
            break
        failed.append(step)
        runnable = without_dependents(runnable, step)
        code = run_unrun_steps(worktree, base, record, log, scratch, command, None, runnable)
        step = record.pop("failed_step", None)
    ran = {step["id"] for step in record["steps"]}
    record["not_run"] = [step for step in wanted if step not in ran]


def run_on_mac(root: Path, sha: str, health: Path, command: list[str], worktree_dir: Path | None = None,
               keep: bool = False) -> dict:
    if not on_a_mac():
        raise InfrastructureError("--mac runs what only a Mac can check, and this is not one")
    started = time.time()
    runs = health / RUNS_DIRECTORY
    runs.mkdir(parents=True, exist_ok=True)
    name = f"{time.strftime('%Y-%m-%dT%H%M%SZ', time.gmtime(started))}.{sha}"
    log = runs / f"{name}.log"
    record: dict = {
        **commit_info(root, sha),
        "started_at": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime(started)),
        "log": str(log),
        "failed_steps": [],
    }
    with checked_out(root, sha, worktree_dir, keep, MAC_WORKTREE_PREFIX) as (worktree, scratch):
        run_steps(worktree, parent_of(root, sha), record, scratch, command)
    skipped = list(GUARD_SKIPPED.finditer(log.read_text(errors="replace")))
    record["unchecked"] = [line[0] for line in skipped]
    unguarded = {line[1] for line in skipped} == GUARD_SOURCES
    record["result"] = "fail" if record["failed_steps"] else UNGUARDED if unguarded else "pass"
    record["duration_seconds"] = round(time.time() - started, 1)
    load = hosts.local_load()
    if load:
        record["local_load"] = load.as_record()
    write_json(runs / f"{name}.json", record)
    write_json(health / RESULT_FILE, record)
    return record


def report(record: dict) -> str:
    failed = record["failed_steps"]
    state = f"FAILED at {', '.join(failed)}" if failed else "passed"
    if record["result"] == UNGUARDED:
        state = "is NOT A PASS: the TCC guard could read neither of its sources"
    lines = [f"post_merge: the Mac-only run of main {record['sha'][:12]} {state} ({record['duration_seconds']:.0f}s)"]
    lines += [f"  not run: {', '.join(record['not_run'])}"] if record["not_run"] else []
    lines += [f"  unchecked: {line}" for line in record["unchecked"]]
    lines += [f"  note: {record['note']}"] if record.get("note") else []
    lines.append(f"  log: {record['log']}")
    if failed:
        lines.append("  Nothing is reverted and no commit is blamed: read the log, then fix forward.")
    return "\n".join(lines)
