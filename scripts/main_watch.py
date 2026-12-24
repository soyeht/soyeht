#!/usr/bin/env python3
"""Run the full gate on new main commits and revert a confirmed culprit (ADR 0092).

    main_watch.py [--apply] [--lower-baseline] [--repo DIR] [--health-dir DIR]
                  [--remote HOST --remote-root PATH] [--editor-meter REPORT] [--worktree DIR]

One pass: fetch `origin/main`; when it moved since the last pass recorded in
`<health-dir>/watch.json`, run `scripts/post_merge.py` once on the newest commit (a batch of
all the new ones). The gate and the culprit search are post_merge's: a red step is rerun
once, a pass is `flaky` and blames nobody. Otherwise the failing step runs on the last green main
as a control: a step that fails there too is the host's or the environment's (result `host`, nothing
is reverted, and the pass stays open: post_merge runs it again after `HOST_RETRY_SECONDS`), and one that passes there starts a search over the commits since, which names one
culprit, or several candidates when commits cannot run the failing step. A search that ends at a commit
that cannot reach the failing step names nobody: that result is `host` too. Before a commit is named, the
step runs once more on the commit before it and once more on it. Unless it passes and then fails, there is
no culprit: the result is `host` or `flaky`, or the commit is only a candidate. A culprit recorded without
those two runs (`recheck`), by an older version of the gate, is a candidate here and is not reverted.

On a confirmed culprit, with `--apply`, it reverts that commit: a branch `main-watch/revert-<sha>`
from `origin/main` with `git revert`, pushed as a new branch, a pull request titled
"Revert <subject>" whose body names the failing step, the commits and the log file (no text of the
log, which is local and unscanned), and `gh pr merge --squash`.
The author of the culprit re-lands a fixed change. It does not revert when the culprit is
ambiguous (candidates), when the run was flaky or `host` or the failing step is unknown, when the culprit
is itself a revert, when it was reverted already, or when the revert does not apply cleanly:
it records and reports instead.

A run whose only failure is the editor measurement (`editor-performance:check` with no report
for this commit's editor files, or a report of other files) is not red: post_merge records it as
`needs-measurement`, with the editor tree hash to measure on VM1, and this script reports that
and exits 4. It never reverts for it, and the pass stays open, so the next pass runs again once
`--editor-meter` (env `SOYEHT_EDITOR_METER`) names a report for that hash. `--editor-meter` and
`--worktree` (env `SOYEHT_POST_MERGE_WORKTREE`, a warm worktree for the gate) go to post_merge.

`--dry-run` is the default: the gate runs and the plan is written, but nothing is pushed or
merged (`--lower-baseline` aside), and the pass is not marked as done, so a later `--apply` still
acts on it. The script only ever creates, pushes and deletes its own revert and lowering branches; it never rewrites
history or touches another branch.

On a green run (`pass` or `needs-measurement`, with no flaky step), `--lower-baseline`, with or
without `--apply` (which implies it), lowers `scripts/quality_baseline.json` to what the run
measured, through a pull request of its own (`main_watch_baseline.py`, ADR 0221). `watch.json` says
what it did in `baseline`; a lowering that could not be made changes no exit code. The revert of a
culprit also reverts the lowerings merged after it; when one does not apply, nothing is reverted.

`<health-dir>/watch.json` holds the last processed commit, the result, the revert and `chronic`:
the steps that flaked at least twice in the last ten runs (`flakes.json`, written by post_merge).
A chronic step is fixed, never skipped. The health directory is `--health-dir`, else
`$SOYEHT_MAIN_HEALTH_DIR`, else `.cache/main-health` of the main checkout (`gate_base`). Exit
codes: 0 green or nothing new, 1 main was red (see the file), 2 the gate could not run,
3 a revert was needed and failed, 4 the editor needs a VM1 measurement, 75 another run is in
progress.
"""

from __future__ import annotations

import argparse
import fcntl
import json
import os
import shutil
import signal
import subprocess
import sys
import tempfile
import time
from dataclasses import asdict, dataclass
from pathlib import Path

import gate_flakes
import gate_worktree
import main_watch_baseline
import post_merge
import post_merge_culprit
import post_merge_editor
import post_merge_lengths
import post_merge_records
from gate_base import main_checkout, main_health_dir
from growth_gate import ALLOWANCE_LABEL, LIMIT, tree_test_lines
from hardening_gate import CommitTree, metrics
from main_watch_pull_request import MergeFailed, delete_branch, identity, land, local_branch, run_command
from verification_gate import revert_lines

STATUS_FILE = "watch.json"
LOCK_FILE = "main_watch.lock"
BRANCH_PREFIX = "main-watch/revert-"
GREEN_EXIT, RED_EXIT, INFRASTRUCTURE_EXIT, REVERT_FAILED_EXIT = 0, 1, 2, 3
NEEDS_MEASUREMENT_EXIT = post_merge_editor.NEEDS_MEASUREMENT_EXIT
HISTORY_LIMIT = 50


@dataclass
class Revert:
    culprit: str
    branch: str
    title: str
    # planned (dry run) | merged | open (pushed, not merged) | skipped | failed
    state: str
    pr: str | None = None
    reason: str | None = None


def read_json(path: Path) -> dict:
    try:
        return json.loads(path.read_text())
    except (OSError, ValueError):
        return {}


def write_json(path: Path, data: dict) -> None:
    post_merge_records.write_json(path, data)


def revert_title(subject: str) -> str:
    return f"Revert {subject}"


def revert_reason(record: dict, culprit: dict) -> str:
    return (
        f"This reverts commit {culprit['sha']}.\n\n"
        f"The full gate failed on main {record['sha'][:12]} at step {record['failed_step']}, and the "
        f"search over the commits since the last green main named {culprit['sha'][:12]} "
        f"as the first one that fails it. The step failed again when run on the same commit, so it is "
        "not flaky, and it passed on the last green main on the same machine, so it is not the machine's."
    )


def revert_body(record: dict, culprit: dict, waiver_lines: list[str] = ()) -> str:
    """No text of the gate log: it is local output that nothing has scanned, and this body is public.
    The step, the commits and the name of the log are enough to find it on the machine that ran it."""
    log = Path(record.get("log", "")).name or "unknown"
    control = (record.get("control") or {}).get("sha")
    return (
        f"{revert_reason(record, culprit)}\n\n"
        f"Failing step: `{record['failed_step']}`\n"
        f"Main at the failure: `{record['sha']}`\n"
        + (f"Last green main, where the step passed: `{control}`\n" if control else "")
        + f"Log: `{log}` in `.cache/main-health` of the machine that ran the gate.\n\n"
        "The author re-lands a fixed change. This revert skips the fast gate: it restores a state "
        "that was green.\n"
        + "".join(f"\n{line}" for line in waiver_lines)
    )


def is_revert_subject(subject: str) -> bool:
    return subject.startswith("Revert ")


def skip_reason(root: Path, culprit: dict) -> str | None:
    """Why this culprit must not be reverted automatically, or None."""
    sha = culprit["sha"]
    if is_revert_subject(culprit["subject"]):
        return "the culprit is a revert: reverting it would restore the failing change"
    on_main = subprocess.run(["git", "merge-base", "--is-ancestor", sha, "origin/main"], cwd=root)
    if on_main.returncode:
        return "the culprit is not in the history of origin/main"
    reverted = gate_worktree.git(root, "log", "origin/main", "--format=%H", "-F",
                              f"--grep=This reverts commit {sha}", check=False)
    if reverted:
        return f"the culprit was reverted already by {reverted.splitlines()[0][:12]}"
    return None


def waiver_lines(root: Path, base: str, head: str, culprit: dict) -> list[str]:
    """The lines a pull request body needs for the gate that runs after its merge: the revert
    restores what the culprit deleted, which can be more test code than the limit allows or a gate
    step, an acceptance or an ignored test that the culprit removed or added."""
    reason = f"this reverts {culprit['sha'][:12]} and restores the state before it"
    before, after = CommitTree(base, root), CommitTree(head, root)
    net = sum(tree_test_lines(after).values()) - sum(tree_test_lines(before).values())
    growth = [f"{ALLOWANCE_LABEL}: {net} lines because {reason}"] if net > LIMIT else []
    return growth + revert_lines(metrics(before), metrics(after), reason)


class LoweringConflict(RuntimeError):
    """The culprit is left on main: a lowering merged after it cannot be reverted with it."""


def apply_revert(root: Path, tree: Path, sha: str) -> bool:
    """Stage the revert of `sha` on top of what is staged; False when it does not apply."""
    parents = gate_worktree.git(root, "rev-list", "--parents", "-n", "1", sha).split()
    options = ["-m", "1"] if len(parents) > 2 else []
    try:
        run_command(["git", "revert", "--no-commit", *options, sha], tree)
    except RuntimeError:
        subprocess.run(["git", "revert", "--abort"], cwd=tree, capture_output=True)
        return False
    return True


def prepare_revert(root: Path, tree: Path, branch: str, culprit: dict, record: dict) -> list[str]:
    """Commit the revert on a new branch from origin/main in `tree`; the waiver lines it needs.
    The baseline lowerings merged after the culprit go back with it (ADR 0221), newest first."""
    gate_worktree.git(root, "worktree", "add", "-B", branch, str(tree), "origin/main")
    lowerings = main_watch_baseline.lowerings_after(root, culprit["sha"])
    for lowering in lowerings:
        if not apply_revert(root, tree, lowering):
            raise LoweringConflict(f"the baseline lowering {lowering[:12]}, merged after the culprit, "
                                   "does not revert cleanly: revert both by hand")
    if not apply_revert(root, tree, culprit["sha"]):
        raise RuntimeError("the revert does not apply cleanly to origin/main")
    message = f"{revert_title(culprit['subject'])}\n\n{revert_reason(record, culprit)}"
    message += "".join(f"\n\nIt also undoes the baseline lowering {sha[:12]}, merged after it."
                       for sha in lowerings)
    run_command(["git", *identity(root), "commit", "--quiet", "-m", message], tree)
    lines = waiver_lines(root, gate_worktree.git(tree, "rev-parse", "origin/main"),
                         gate_worktree.git(tree, "rev-parse", "HEAD"), culprit)
    if lines:
        message = message + "".join(f"\n\n{line}" for line in lines)
        run_command(["git", *identity(root), "commit", "--quiet", "--amend", "-m", message], tree)
    return lines


def revert_culprit(root: Path, record: dict, culprit: dict, apply: bool, gh: list[str],
                   scratch: Path) -> Revert:
    branch = BRANCH_PREFIX + culprit["sha"][:12]
    title = revert_title(culprit["subject"])
    reason = skip_reason(root, culprit)
    if reason:
        return Revert(culprit["sha"], branch, title, "skipped", reason=reason)
    if not apply:
        return Revert(culprit["sha"], branch, title, "planned", reason="dry run; pass --apply")
    tree = scratch / "revert-tree"
    try:
        with local_branch(root, tree, branch):
            lines = prepare_revert(root, tree, branch, culprit, record)
            url = land(root, branch, title, revert_body(record, culprit, lines), gh)
    except MergeFailed as error:
        return Revert(culprit["sha"], branch, title, "open", pr=error.url, reason=str(error))
    except LoweringConflict as error:
        return Revert(culprit["sha"], branch, title, "skipped", reason=str(error))
    except (RuntimeError, subprocess.CalledProcessError, OSError) as error:
        return Revert(culprit["sha"], branch, title, "failed", reason=str(error))
    delete_branch(root, branch)
    return Revert(culprit["sha"], branch, title, "merged", pr=url)


def is_confirmed(record: dict) -> bool:
    """The step passed on the commit before the culprit and then failed on the culprit (`recheck`)."""
    runs = record.get("recheck") or []
    return ([run.get("result") for run in runs] == [post_merge_culprit.GOOD, post_merge_culprit.BAD]
            and runs[1].get("sha") == record["culprit"]["sha"])


def without_unconfirmed_culprit(record: dict) -> dict:
    """The record, with a culprit that its own evidence does not confirm turned into a candidate."""
    culprit = record.get("culprit")
    if not culprit or is_confirmed(record):
        return record
    note = (f"the record names {culprit['sha'][:12]} without the two last runs that confirm a culprit, so it is a "
            f"candidate and is not reverted; run the gate again with post_merge.py --force --sha {record['sha'][:12]}")
    return {**record, "culprit": None, "candidates": [culprit],
            "note": "; ".join(filter(None, [record.get("note"), note]))}


def classify(record: dict) -> str:
    if record.get("result") == "pass":
        return "green"
    if record.get("result") == post_merge_editor.NEEDS_MEASUREMENT:
        return "needs-measurement"
    if record.get("result") == "flaky":
        return "flaky"
    if record.get("result") == post_merge_records.HOST_RESULT:
        return "host"
    if record.get("culprit") and is_confirmed(record):
        return "culprit"
    if record.get("candidates"):
        return "ambiguous"
    return "unknown"


def decide(root: Path, record: dict, apply: bool, gh: list[str], scratch: Path) -> tuple[str, Revert | None]:
    """(result, revert) for a recorded run."""
    kind = classify(record)
    if kind == "culprit":
        revert = revert_culprit(root, record, record["culprit"], apply, gh, scratch)
        outcomes = {"merged": "red-reverted", "planned": "red-revert-planned", "open": "red-revert-open",
                    "skipped": "red-not-reverted", "failed": "red-revert-failed"}
        return outcomes[revert.state], revert
    outcomes = {"green": "green", "flaky": "flaky", "host": "host", "ambiguous": "red-ambiguous", "unknown": "red-unknown",
                "needs-measurement": post_merge_editor.NEEDS_MEASUREMENT}
    return outcomes[kind], None


def new_commits(root: Path, last: str | None, head: str) -> list[str]:
    if not last:
        return [head]
    known = subprocess.run(["git", "cat-file", "-e", f"{last}^{{commit}}"], cwd=root, capture_output=True)
    if known.returncode:
        return [head]
    return gate_worktree.git(root, "rev-list", "--first-parent", "--reverse", f"{last}..{head}",
                          check=False).split()


def summary(result: str, head: str, record: dict, revert: Revert | None, chronic: list[dict]) -> str:
    lines = [f"main_watch: {result} at {head[:12]}"]
    if record.get("failed_step"):
        lines.append(f"  failing step: {record['failed_step']}")
    for commit in record.get("candidates", []):
        lines.append(f"  candidate: {commit['sha'][:12]} {commit['subject']}")
    if record.get("editor_tree_hash"):
        lines.append(f"  editor tree to measure on VM1: {record['editor_tree_hash']}")
    if record.get("note"):
        lines.append(f"  note: {record['note']}")
    if revert:
        lines.append(f"  revert of {revert.culprit[:12]}: {revert.state}"
                     + (f" ({revert.reason})" if revert.reason else "")
                     + (f" {revert.pr}" if revert.pr else ""))
    for step in chronic:
        lines.append(f"  chronic flake: {step['step']} flaked in {step['flakes']} of the last {step['runs']} "
                     "runs; fix it, do not skip it")
    return "\n".join(lines)


def run_pass(root: Path, health: Path, arguments: argparse.Namespace) -> int:
    status_path = health / STATUS_FILE
    status = read_json(status_path)
    gh = arguments.gh.split()
    base = {**status, "dry_run": not arguments.apply,
            "checked_at": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime())}
    try:
        gate_worktree.git(root, "fetch", "origin", "main")
        head = gate_worktree.git(root, "rev-parse", "origin/main")
    except RuntimeError as error:  # not a red main (exit 1); the next pass tries again
        write_json(status_path, {**base, "result": "infrastructure", "note": "origin/main could not be fetched"})
        print(f"main_watch: {error}; no gate ran and nothing was reverted", file=sys.stderr)
        return INFRASTRUCTURE_EXIT
    commits = new_commits(root, status.get("last_sha"), head)
    base["head"] = head
    if not commits:
        write_json(status_path, {**base, "result": "idle"})
        print(f"main_watch: nothing new on origin/main since {head[:12]}")
        for line in post_merge_lengths.list_lines(health):  # a pass that runs the gate prints them there
            print(line)
        return GREEN_EXIT
    argv = ["--repo", str(root), "--sha", head, "--health-dir", str(health),
            "--check-all", arguments.check_all]
    for option, value in (("--since", arguments.since), ("--remote", arguments.remote),
                          ("--remote-root", arguments.remote_root),
                          ("--editor-meter", arguments.editor_meter), ("--worktree", arguments.worktree)):
        if value:
            argv += [option, value]
    code = post_merge.main(argv)
    if code == post_merge.BUSY_EXIT:
        return post_merge.BUSY_EXIT
    record = without_unconfirmed_culprit(read_json(health / f"{head}.json"))
    if code not in (0, 1, NEEDS_MEASUREMENT_EXIT) or not record:
        write_json(status_path, {**base, "result": "infrastructure", "note": "the gate could not run"})
        print("main_watch: the gate could not run; nothing was recorded or reverted", file=sys.stderr)
        return INFRASTRUCTURE_EXIT
    scratch = Path(tempfile.mkdtemp(prefix="soyeht-main-watch-", dir=gate_worktree.scratch_root()))
    try:
        result, revert = decide(root, record, arguments.apply, gh, scratch)
        lowering = main_watch_baseline.lower(root, record, arguments.apply or arguments.lower_baseline,
                                             gh, scratch)
    finally:
        shutil.rmtree(scratch, ignore_errors=True)
    chronic = gate_flakes.chronic_steps(health)
    history = (status.get("reverts", []) + ([asdict(revert)] if revert else []))[-HISTORY_LIMIT:]
    update = {
        **base, "result": result, "batch": len(commits), "failed_step": record.get("failed_step"),
        "log": record.get("log"), "culprit": record.get("culprit"),
        "candidates": record.get("candidates", []), "note": record.get("note"),
        "revert": asdict(revert) if revert else None, "reverts": history,
        "editor_tree_hash": record.get("editor_tree_hash"),
        "chronic": chronic,
        "baseline": asdict(lowering) if lowering else None,
    }
    # A dry run leaves the pass open for a later --apply; so does a missing measurement, which
    # runs again (cheaply, from the record) until a report for its hash is given, and a `host`
    # result, which nobody has fixed yet: post_merge runs it again after HOST_RETRY_SECONDS (until
    # then a pass only reads the record, so passes that come round quickly run no gate).
    if arguments.apply and result not in (post_merge_editor.NEEDS_MEASUREMENT, post_merge_records.HOST_RESULT):
        update["last_sha"] = head
    # The lowering this pass merged on top of `head` needs no run of its own, dry run or not.
    if result == "green" and lowering and lowering.covered:
        update["head"] = update["last_sha"] = lowering.covered
    write_json(status_path, update)
    print(summary(result, head, record, revert, chronic))
    if lowering:
        print(lowering.line())
    if revert and revert.state in ("failed", "open"):
        return REVERT_FAILED_EXIT
    if result == post_merge_editor.NEEDS_MEASUREMENT:
        return NEEDS_MEASUREMENT_EXIT
    return GREEN_EXIT if result == "green" else RED_EXIT


def terminate(signal_number: int, frame) -> None:
    raise SystemExit(128 + signal_number)


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--apply", action="store_true", help="push and merge the revert of a confirmed culprit")
    mode.add_argument("--dry-run", action="store_true", help="the default: change nothing outside .cache")
    parser.add_argument("--lower-baseline", action="store_true",
                        help="open and merge the lowering of the quality baseline, also in a dry run")
    parser.add_argument("--repo", type=Path, default=Path(__file__).resolve().parents[1])
    parser.add_argument("--health-dir", type=Path)
    parser.add_argument("--since", help="last known green commit when none is recorded")
    parser.add_argument("--check-all", default="bash scripts/check_all.sh")
    parser.add_argument("--remote", metavar="HOST")
    parser.add_argument("--remote-root", metavar="PATH")
    parser.add_argument("--editor-meter", metavar="REPORT", default=os.environ.get(post_merge_editor.EDITOR_METER_ENV),
                        help="the VM1 editor measurement for the gate")
    parser.add_argument("--worktree", metavar="DIR", default=os.environ.get(post_merge.WORKTREE_ENV),
                        help="a warm worktree for the gate, kept between runs")
    parser.add_argument("--gh", default=os.environ.get("SOYEHT_GH", "gh"), help="the GitHub CLI command")
    arguments = parser.parse_args(argv)
    if bool(arguments.remote) != bool(arguments.remote_root):
        parser.error("--remote and --remote-root go together")
    root = main_checkout(arguments.repo)
    health = arguments.health_dir or main_health_dir(arguments.repo)
    health.mkdir(parents=True, exist_ok=True)
    with (health / LOCK_FILE).open("w") as lock:
        try:
            fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except OSError:
            print("main_watch: another run is in progress", file=sys.stderr)
            return post_merge.BUSY_EXIT
        signal.signal(signal.SIGTERM, terminate)
        return run_pass(root, health, arguments)


if __name__ == "__main__":
    sys.exit(main())
