#!/usr/bin/env python3
"""Run the full gate on a main commit and find the culprit when it is red (ADR 0089).

    post_merge.py [--sha COMMIT] [--health-dir DIR] [--keep] [--force]
                  [--remote HOST --remote-root PATH] [--editor-meter REPORT] [--worktree DIR]
    post_merge.py --mac [--sha COMMIT] [--health-dir DIR] [--keep] [--worktree DIR]

In a clean worktree of the commit (default: `origin/main` after a fetch) it runs
`scripts/check_all.sh --tier full` against the commit's parent, then records
`<health-dir>/<sha>.json`, the log `<sha>.log`, `latest.json` and, when green,
`last_green.json`. A `needs-measurement` run (every step passed except the editor measurement,
which VM1 collects separately) counts as green here: it is where the culprit search starts. A
`flaky`, `host` or `fail` run never does. A green record also holds `quality_baseline`, what the
`quality:check` step of the run measured (ADR 0221).
The directory is `--health-dir`, else `$SOYEHT_MAIN_HEALTH_DIR`, else `.cache/main-health` of the
main checkout (`gate_base.main_health_dir`, which the fast plan reads too).

When the gate is red it first reruns the failing step once on the same commit: if that
passes the failure is recorded as flaky and no commit is blamed, but the run goes on: the steps the
failed run never reached are run too (the gate stops at its first failure), so `flaky` says that the
rest passed. One of them that fails is judged in its turn (rerun, then culprit search). Every flake is
added to the ledger `<health-dir>/flakes.json` (step, sha, load, date; `gate_flakes.py`), from which
`main_watch.py` reports a step with 2 or more flakes in the last 10 runs as `chronic`. A timing-sensitive step (a
latency limit: the `timing` area and `editor-performance:rust`) records the load average of the
host it ran on, and when that is over `LOAD_PER_CPU_LIMIT` per processor the one rerun is made
after waiting (all the waiting of a run shares `LOAD_WAIT_BUDGET_SECONDS`) for the load to drop;
the culprit search waits the same way before each probe, on the host the rerun used. With `--remote`
that host is the quiet Linux one: the timing steps are in `REMOTE_AREAS`, so they run there from
the first run. A host still busy after the budget makes a failed rerun inconclusive (recorded
`flaky`) and a probe that fails on it is skipped, so it blames nobody. Otherwise it runs the
failing step on the last green main itself, on this host, as a control (also when only one commit
came since): a step that fails there too is the host's or the environment's, the record's result
is `host` (a failing control is run once more first, so a flake there does not hide a regression),
and no commit is blamed or reverted; one that cannot run there blames nobody either. A recorded `host`
run is run again by a later pass, not sooner than `HOST_RETRY_SECONDS` after it started.
Only when it passes there does it find the culprit among the first-parent commits since the last
green main, running only the failing step (`check_all.sh --only STEP_ID`, with the steps it depends on) on a binary search of
them. When the search ends at a commit whose paths cannot select the area of the failing step
(`gate_plan.can_break`), the result is `host` as well: the step ran the same code there as on the commit
before it. Any other commit is named only when the step, run once more, passes on the commit before it
and then fails on it again (`post_merge_culprit.recheck`). It never pushes, reverts or edits main: it reports the culprit commit, the failing
step and the log, and exits 1. A commit that cannot run the step, or cannot be checked
out, is skipped; if that leaves several candidates, all of them are reported.

With `--remote HOST --remote-root PATH` the steps of the areas that run on Linux (`REMOTE_AREAS`:
engine, desktop, e2e, timing) run on HOST over ssh, through `scripts/remote_gate.sh` of the checkout at
PATH (docs/dev-local.md), and the other steps (the Swift packages, the Mac and iOS apps, the
editor measurement, the dictation tests, the `always` checks) run here. The
Rust half of the editor check is the engine step `editor-performance:rust`, so it runs on the
host too. The two halves run at the same time, as in the pre-merge gate; both are reported, so a failure
in one half does not hide one in the other (each is judged in its turn). When the host could not run the
gate at all (ssh failed, its worktree is busy), the local half is stopped and nothing is recorded.

The editor measurement is the VM1 report `.cache/editor-performance-vm.json`, which a fresh
worktree does not have. `--editor-meter REPORT` (env `SOYEHT_EDITOR_METER`) copies it into the
run's worktree before the gate. Without a valid report for the commit's editor files,
`editor-performance:check` fails for a reason that is not main's: the run is recorded as
`needs-measurement` with the editor tree hash to measure, the steps after it still run, nothing is
reverted and no culprit is searched, and the exit code is 4. A measured latency at or over the
limit on a matching hash stays red. A `needs-measurement` commit runs again once `--editor-meter`
names a report for its hash.

`--worktree DIR` (env `SOYEHT_POST_MERGE_WORKTREE`) keeps one worktree between runs instead of a
temporary one, so the cargo targets stay warm: each run checks out the commit there with
`git checkout --detach --force` and `git clean -fdx`, keeping `engine/target`,
`apps/desktop/target`, `.cache/apple-packages` and the VM1 report. The Swift `.build` directories
and Xcode's derived data go: their incremental builds miss cross-module changes across checkouts
and leave stale objects. The culprit search checks out its probes there too. Only a worktree this
script created (it marks its git directory) is ever reused; the main checkout, the checkout the
script runs from, any other worktree and any other directory are refused, and a worktree that
cannot be prepared (a killed git left `index.lock`) is recreated. DIR is for this script alone:
never point another worktree's build at the same directories.

A `--force` rerun of a recorded commit keeps the run it replaces: that run's log, timings and
record move to `<health-dir>/history/<sha>.<started_at>.*`, and the new record names it in
`previous` (its result, failed step and log), so a flaky failure stays evidence. Nothing prunes
`history/`, and an archive is never overwritten (a repeated stem gets a `-N` suffix).

`--mac` is another run, made once a day and on demand: on this Mac, the steps that `--remote` sends to the
Linux host although macOS can answer them differently (`post_merge_mac.py`: the end-to-end suites with the
TCC guard, the engine's lint, build and tests). It writes `<health-dir>/mac.json` and nothing that the rest
of this description names, blames no commit, has its own lock, and keeps its worktree beside the other
(DIR with `-mac` after its name). It exits 1 when a step failed, and 3 when none did but the TCC guard could
read neither of its sources (`unguarded`: not a pass).

Only one run at a time (a lock in the health directory). A problem of the machine, not of
main (no restricted vocabulary, a fetch that fails, a gate that cannot start) writes no record and exits 2.
Every gate run gets `--event-file` with the checked commit's message as a pull request (subject
as title, the rest as body), because a squash merge keeps the pull request's text there: the
`Verification change:` waiver (`verification_gate.py`), the `Test growth allowance:` line (`growth_gate.py`) and the forbidden-terms scan read it as
they read the pull request before the merge. The culprit search checks each commit with its own.

The gate runs with `--merged`, so its function length step reports and never fails. The run lists every
function of the commit over the limit (`post_merge_lengths.py`) in its record, as `long_functions`, and in
`<health-dir>/long_functions.json` for the newest main that was checked; it prints that list each time.

The coordinator session runs this after each merge or every few merges; the editor
measurement on the VM is collected separately, when the editor hash changes.
"""

from __future__ import annotations

import argparse
import fcntl
import json
import os
import signal
import sys
import time
from pathlib import Path

import gate_flakes
import post_merge_hosts as hosts
import post_merge_mac
from gate_base import main_checkout, main_health_dir
from gate_worktree import WORKTREE_PREFIX, InfrastructureError, checked_out, git, remove_stale_worktrees
from post_merge_editor import (EDITOR_METER_ENV, EDITOR_STEP, GREEN_RESULTS, NEEDS_MEASUREMENT,
                               NEEDS_MEASUREMENT_EXIT, install_editor_meter, lacks_measurement, measured_since)
from post_merge_gate import INFRASTRUCTURE_EXITS, failing_step, fuzz_seed_of, run_gate
from post_merge_hosts import Remote
from post_merge_investigate import UnjudgedFailure, investigate, settle_missing_measurement
from post_merge_lengths import keep_list, list_lines, long_functions
from post_merge_records import (archive_previous_run, commit_info, host_retry_due, parent_of, read_record, report,
                                write_json)
from quality_core import read_measured

BUSY_EXIT = 75
LOCK_FILE = "post_merge.lock"
# A persistent worktree (--worktree), see gate_worktree.py, keeps its cargo targets between runs.
WORKTREE_ENV = "SOYEHT_POST_MERGE_WORKTREE"


def run(root: Path, sha: str, health: Path, command: list[str], since: str | None = None,
        keep: bool = False, remote: Remote | None = None, editor_meter: Path | None = None,
        worktree_dir: Path | None = None) -> dict:
    sha = git(root, "rev-parse", sha)
    log, timings = health / f"{sha}.log", health / f"{sha}.timings.json"
    health.mkdir(parents=True, exist_ok=True)
    # The seed holds until the run, and its culprit search, are over.
    with fuzz_seed_of(sha), checked_out(root, sha, worktree_dir, keep) as (worktree, scratch):
        meter = install_editor_meter(editor_meter, worktree)
        started = time.time()
        previous = archive_previous_run(health, sha)
        log.write_bytes(b"")  # the earlier run, if any, is in the history now
        code = run_gate(worktree, parent_of(root, sha), None, log, timings, command, remote)
        if code in INFRASTRUCTURE_EXITS:
            raise InfrastructureError(f"the gate could not run (exit {code}); see {log}")
        record: dict = {
            "sha": sha,
            "subject": commit_info(root, sha)["subject"],
            "result": "pass" if code == 0 else "fail",
            "exit_code": code,
            "started_at": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime(started)),
            "duration_seconds": round(time.time() - started, 1),
            "log": str(log),
            "editor_meter": meter,
            "steps": [],
        }
        if previous:
            record["previous"] = previous
        if remote:
            record["remote"] = remote.host
        local = hosts.local_load()  # a run that passed on a loaded host is worth knowing about too
        if local:
            record["local_load"] = local.as_record()
        try:
            record["steps"] = json.loads(timings.read_text())["latest"]["steps"]
        except (OSError, ValueError, KeyError):
            record["note"] = "no per-step timings were recorded"
        if code:
            record["failed_step"] = failing_step(log, timings)
            if record["failed_step"] == EDITOR_STEP and lacks_measurement(log):
                code = settle_missing_measurement(worktree, parent_of(root, sha), record, log,
                                                  scratch, command, remote)
                record["duration_seconds"] = round(time.time() - started, 1)
        if code:
            try:
                investigate(root, worktree, scratch, health, record, since, command, remote,
                            persistent=worktree_dir is not None)
            except UnjudgedFailure:
                raise  # nothing is recorded, and a later pass runs the gate again
            except RuntimeError as error:  # the record of the red run is still written
                record["note"] = f"the culprit search failed: {error}"
        measured = read_measured(worktree, sha) if record["result"] in GREEN_RESULTS else None
        if measured:  # what the watch lowers the baseline to (ADR 0221)
            record["quality_baseline"] = measured
        try:
            record["long_functions"] = long_functions(root, sha)
            keep_list(root, health, sha, record["long_functions"])
        except Exception as error:  # noqa: BLE001 - whatever the parser raises, the gate has run: keep its record
            # Said here and in the record; the list of the run before stays, and names its commit.
            record["long_functions_unknown"] = f"{type(error).__name__}: {error}"
            print(f"post_merge: the function lengths could not be read ({type(error).__name__}: {error})", file=sys.stderr)
        write_json(health / f"{sha}.json", record)
        write_json(health / "latest.json", record)
        if record["result"] in GREEN_RESULTS:
            write_json(health / "last_green.json", {"sha": sha, "at": record["started_at"]})
        gate_flakes.record_run(health, record)  # last: the ledger never holds back the green marker
        return record


def run_mac(root: Path, sha: str, health: Path, command: list[str], worktree_dir: Path | None, keep: bool) -> int:
    try:
        record = post_merge_mac.run_on_mac(root, sha, health, command, worktree_dir, keep)
    except RuntimeError as error:  # git or the gate could not run: not a step that failed (exit 1)
        print(f"post_merge: {error}; nothing was recorded", file=sys.stderr)
        return 2
    print(post_merge_mac.report(record))
    return {"pass": 0, post_merge_mac.UNGUARDED: post_merge_mac.UNGUARDED_EXIT}.get(record["result"], 1)


def terminate(signal_number: int, frame) -> None:
    raise SystemExit(128 + signal_number)


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--sha", help="commit to check (default: origin/main after a fetch)")
    parser.add_argument("--repo", type=Path, default=Path(__file__).resolve().parents[1])
    parser.add_argument("--health-dir", type=Path)
    parser.add_argument("--since", help="last known green commit when none is recorded")
    parser.add_argument("--check-all", default="bash scripts/check_all.sh",
                        help="the gate command run in each worktree")
    parser.add_argument("--remote", metavar="HOST",
                        help="run the engine, desktop, e2e and timing steps on this host over ssh")
    parser.add_argument("--remote-root", metavar="PATH",
                        help="the checkout on the host that has scripts/remote_gate.sh")
    parser.add_argument("--editor-meter", type=Path, metavar="REPORT",
                        help=f"the VM1 editor measurement to copy into the worktree (${EDITOR_METER_ENV})")
    parser.add_argument("--worktree", type=Path, metavar="DIR", default=os.environ.get(WORKTREE_ENV) or None,
                        help=f"reuse this worktree between runs, keeping its build directories (${WORKTREE_ENV})")
    parser.add_argument("--mac", action="store_true",
                        help="run on this Mac only what --remote sends away and macOS can answer differently")
    parser.add_argument("--keep", action="store_true", help="keep the temporary worktree")
    parser.add_argument("--force", action="store_true", help="run again for a recorded commit")
    arguments = parser.parse_args(argv)
    if bool(arguments.remote) != bool(arguments.remote_root):
        parser.error("--remote and --remote-root go together")
    if arguments.mac and (arguments.remote or arguments.since or arguments.force or arguments.editor_meter):
        parser.error("--mac takes no --remote, --since, --force or --editor-meter: it runs here, always, blames no "
                     "commit and has no editor measurement")
    if arguments.editor_meter is None and os.environ.get(EDITOR_METER_ENV):
        arguments.editor_meter = Path(os.environ[EDITOR_METER_ENV])
    remote = Remote(arguments.remote, arguments.remote_root) if arguments.remote else None
    if not arguments.mac and not os.environ.get("FORBIDDEN_TERMS"):  # no step of the Mac scans for them
        print("post_merge: provide FORBIDDEN_TERMS through the environment; nothing was recorded",
              file=sys.stderr)
        return 2
    root = main_checkout(arguments.repo)
    health = arguments.health_dir or main_health_dir(arguments.repo)
    health.mkdir(parents=True, exist_ok=True)
    # Absolute, whatever the working directory: git resolves a relative path against its own.
    worktree_dir = arguments.worktree.resolve() if arguments.worktree else None
    lock_file, prefix = LOCK_FILE, WORKTREE_PREFIX
    if arguments.mac:
        lock_file, prefix = post_merge_mac.LOCK_FILE, post_merge_mac.MAC_WORKTREE_PREFIX
        worktree_dir = worktree_dir and worktree_dir.with_name(worktree_dir.name + post_merge_mac.MAC_WORKTREE_SUFFIX)
    with (health / lock_file).open("w") as lock:
        try:
            fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except OSError:
            print("post_merge: another run is in progress", file=sys.stderr)
            return BUSY_EXIT
        signal.signal(signal.SIGTERM, terminate)
        remove_stale_worktrees(root, worktree_dir, prefix)
        try:
            if arguments.sha is None:
                git(root, "fetch", "origin", "main")
            sha = git(root, "rev-parse", arguments.sha or "origin/main")
        except RuntimeError as error:  # not a step that failed (exit 1)
            print(f"post_merge: {error}; nothing was recorded", file=sys.stderr)
            return 2
        if arguments.mac:
            return run_mac(root, sha, health, arguments.check_all.split(), worktree_dir, arguments.keep)
        recorded = read_record(health / f"{sha}.json")
        if (health / f"{sha}.json").exists() and not arguments.force and not host_retry_due(
                recorded) and not measured_since(recorded, arguments.editor_meter):
            print(*[f"post_merge: {sha[:12]} is already recorded in {health}", *list_lines(health)], sep="\n")
            return NEEDS_MEASUREMENT_EXIT if recorded.get("result") == NEEDS_MEASUREMENT else 0
        try:
            record = run(root, sha, health, arguments.check_all.split(), arguments.since, arguments.keep,
                         remote, arguments.editor_meter, worktree_dir)
        except InfrastructureError as error:
            print(f"post_merge: {error}; nothing was recorded", file=sys.stderr)
            return 2
    print(*[report(record), *list_lines(health)], sep="\n")
    if record["result"] == NEEDS_MEASUREMENT:
        return NEEDS_MEASUREMENT_EXIT
    return 0 if record["result"] == "pass" else 1


if __name__ == "__main__":
    sys.exit(main())
