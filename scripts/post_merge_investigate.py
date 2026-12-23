"""What the gate does with a failing step (ADR 0089): rerun it once on the host it ran on, call a
pass a flake, run the steps a failed run never reached, and otherwise blame a commit.
"""

from __future__ import annotations

import json
from dataclasses import dataclass
from pathlib import Path
from typing import Callable

import check_editor_performance
import gate_flakes
import post_merge_hosts as hosts
from gate_worktree import InfrastructureError
from post_merge_culprit import BAD, GOOD, Search, can_be_culprit, last_green, locate_culprit, search_range
from post_merge_editor import EDITOR_STEP, NEEDS_MEASUREMENT, lacks_measurement
from post_merge_gate import (INFRASTRUCTURE_EXITS, UNREPEATABLE, UNSUPPORTED_STEP_EXIT, failing_step, gate_step_areas,
                             run_gate, step_with_prerequisites)
from post_merge_hosts import REMOTE_AREAS, Load, Remote, WaitBudget, busy_after, is_timing_sensitive
from post_merge_records import HOST_RESULT, commit_info, parent_of

class UnjudgedFailure(InfrastructureError):
    """A step failed in the run and could not be judged (rerun, searched): the run is not recorded, so
    that a later pass runs it again, instead of recording a verdict that leaves that failure out."""


@dataclass
class Rerun:
    """The one rerun of a failing step: its exit code, how it ran, and where it ran."""

    code: int
    measure: Callable[[], Load | None]  # the load of the host the step runs on
    note: str = ""
    busy_after: Load | None = None  # the host was busy when a failed rerun ended: inconclusive
    load: Load | None = None  # the load of that host before the rerun, for a timing step


def rerun_on_quiet_host(worktree: Path, base: str | None, step: str, scratch: Path, command: list[str],
                        remote: Remote | None, areas: dict[str, str] | None, record: dict,
                        budget: WaitBudget) -> Rerun:
    """The one rerun of the failing step, on the host it ran on. A timing-sensitive step that failed
    on a busy host is rerun after the load drops (the budget bounds all waiting); a rerun that fails
    while its host is busy is inconclusive. The timing steps run on the remote host when there is
    one (`REMOTE_AREAS`), so it is the quiet Linux host that is measured there."""
    selection = step_with_prerequisites(step)
    timing = is_timing_sensitive(step, areas)
    on_remote = remote is not None and (areas or {}).get(step) in REMOTE_AREAS

    def measure() -> Load | None:
        return hosts.remote_load(remote) if on_remote else hosts.local_load()

    def rerun(note: str = "", load: Load | None = None) -> Rerun:
        code = run_gate(worktree, base, selection, None, scratch / "rerun.json", command, remote)
        noisy = busy_after(measure) if timing and code and code not in INFRASTRUCTURE_EXITS else None
        return Rerun(code, measure, note, noisy, load)

    load = measure() if timing else None
    if load is not None:
        record["load"] = load.as_record()
    if load is None or not load.busy():
        return rerun(load=load)
    quiet = hosts.wait_until_quiet(measure, budget)
    note = f"{load.describe()} is busy; rerun after waiting"
    if quiet is not None:
        record["load_before_rerun"] = quiet.as_record()
        note += f" ({quiet.describe()}{', still busy' if quiet.busy() else ''})"
    return rerun(note, load)


def finish_after_flake(root: Path, worktree: Path, scratch: Path, record: dict, command: list[str],
                       remote: Remote | None, areas: dict[str, str] | None, load_note: str) -> bool:
    """A flaky step stopped the first run before the steps after it: run them, so that `flaky` says
    what else was verified. True when the record is settled (they passed, or could not run and the
    note says they are unverified); False when one failed, which is now `failed_step`."""
    log, base = Path(record["log"]), parent_of(root, record["sha"])
    code = run_unrun_steps(worktree, base, record, log, scratch, command, remote, areas)
    other = gate_flakes.unjudged_failure(record)
    if other and code in INFRASTRUCTURE_EXITS:
        # The other half of the run failed as well and can be judged only once the host or the gate
        # runs: a `flaky` record would hide it and is not retried, so nothing is recorded.
        raise UnjudgedFailure(f"{other} failed in the run and was not judged: the steps after the flake of "
                                  f"{record['failed_step']} could not run (exit {code})")
    if other and code == 0:  # judged next, as any failing step is
        record["failed_step"], code = other, 1
    if code and code not in INFRASTRUCTURE_EXITS:
        if record["failed_step"] == EDITOR_STEP and lacks_measurement(log):
            code = settle_missing_measurement(worktree, base, record, log, scratch, command, remote)
        if code:
            return False
    tail = ("the steps after it ran and passed" if not code else
            f"the steps after it could not be run (exit {code}) and are unverified")
    if record["result"] != NEEDS_MEASUREMENT:  # that run is green for the search; its note says why
        flaked = ", ".join(flake["step"] for flake in record["flaky_steps"])
        record["result"] = "flaky"
        record["note"] = (f"step {flaked} passed when run again on the same commit; no commit is "
                          f"blamed, and {tail}{load_note}")
    return True


def investigate(root: Path, worktree: Path, scratch: Path, health: Path, record: dict,
                since: str | None, command: list[str], remote: Remote | None = None,
                persistent: bool = False) -> None:
    """Fill in the culprit of a red run: a flaky step blames nobody, and the steps it hid still run
    (one of them may fail in its turn, and is then judged the same way)."""
    sha = record["sha"]
    areas = gate_step_areas(worktree, command)
    budget = WaitBudget()
    while True:
        step = record.get("failed_step")
        if not step:
            record["note"] = "the failing step is unknown, so the culprit was not searched"
            return
        if step in UNREPEATABLE:
            record["note"] = (f"{step} cannot be judged alone: it compares what the suites of this run did, so it "
                              "was not run again and no commit is blamed; read the log. The steps after it did not run")
            return
        again = rerun_on_quiet_host(worktree, parent_of(root, sha), step, scratch, command, remote, areas,
                                    record, budget)
        if again.code in INFRASTRUCTURE_EXITS:  # a busy or unreachable host says nothing about a commit
            raise InfrastructureError(f"the rerun of {step} could not run (exit {again.code})")
        load_note = f" ({again.note})" if again.note else ""
        if again.code == 0:
            flaked = record.setdefault("flaky_steps", [])
            flaked.append(gate_flakes.flaky_step(step, record, again.load and again.load.as_record()))
            if finish_after_flake(root, worktree, scratch, record, command, remote, areas, load_note):
                return
            if record["failed_step"] in {flake["step"] for flake in flaked}:
                # The same step fails in the batch and passes alone (or the run left no step times
                # to tell it apart): judging it again would never end. Each pass adds a new step.
                record["result"] = "flaky"
                record["note"] = (f"step {record['failed_step']} fails in the full run and passes when run "
                                  "alone; the steps after it cannot be told apart, so no commit is blamed")
                return
            continue
        break
    if again.busy_after:
        record.setdefault("flaky_steps", []).append(
            gate_flakes.flaky_step(step, record, again.busy_after.as_record(), gate_flakes.INCONCLUSIVE))
        record["result"] = "flaky"
        record["load_after_rerun"] = again.busy_after.as_record()
        record["note"] = (f"step {step} failed again, but {again.busy_after.describe()} is busy: the result is "
                          f"inconclusive, no commit is blamed and the next pass measures it again{load_note}")
        return
    blame(root, worktree, scratch, health, record, since, command, remote, persistent, again, budget, areas)


def blame(root: Path, worktree: Path, scratch: Path, health: Path, record: dict, since: str | None,
          command: list[str], remote: Remote | None, persistent: bool, again: Rerun,
          budget: WaitBudget, areas: dict[str, str] | None) -> None:
    """The failing step failed again: run it on the last green main, and only when it passes there
    name the commit that broke it, or the candidates. A commit that cannot reach the step is not named,
    nor is one that a last run of the step on it and on the commit before it does not confirm."""
    sha, step = record["sha"], record["failed_step"]
    earlier = [flake["step"] for flake in record.get("flaky_steps", [])]
    green = last_green(health, since)
    commits = search_range(root, green, sha)
    if green is None:
        record["note"] = "no known green main to search from; pass --since"
    elif not commits:
        record["note"] = (f"no commit between the last green main {green[:12]} and this one on the "
                          "first-parent line (is it an ancestor?), so there is nothing to search")
    else:
        # Also for one commit: the step has not been run on the last green main on this host yet.
        result = locate_culprit(root, worktree, green, commits, step, command, scratch, remote, persistent,
                                again.measure if is_timing_sensitive(step, areas) else None, budget,
                                lambda commit: can_be_culprit(root, worktree, commit, (areas or {}).get(step),
                                                              persistent))
        settle_control(root, record, green, commits, result)
        if result.cleared:
            clear_culprit(record, again.measure())
        elif result.recheck:
            settle_recheck(root, record, result)
    notes = [record.get("note"), f"the rerun also failed ({again.note})" if again.note else None]
    if earlier:
        notes.append(f"{', '.join(earlier)} flaked earlier in this run and passed when run again")
    if any(notes):
        record["note"] = "; ".join(note for note in notes if note)


def settle_control(root: Path, record: dict, green: str, commits: list[str], result: Search) -> None:
    """Write what the control run on the last green main decided."""
    step = record["failed_step"]
    record["control"] = {"sha": green, "result": result.control}
    if result.control == BAD:
        record["result"] = HOST_RESULT
        note_flake(record, gate_flakes.FAILED_ON_GREEN)
        record["note"] = (f"step {step} fails on the last green main {green[:12]} too, on this host (twice): "
                          "the failure is the host's or the environment's, no commit is blamed and "
                          "nothing is reverted")
    elif result.control != GOOD:
        # The search did not start, so the commits that changed since stay in the note.
        changed = "; ".join(f"{c['sha'][:12]} {c['subject']}" for c in (commit_info(root, c) for c in commits))
        record["note"] = (f"step {step} could not be run on the last green main {green[:12]} to check "
                          f"the host, so no commit is blamed (commits since: {changed})")
    elif result.culprit:
        record["culprit"] = commit_info(root, result.culprit)
    elif not result.suspect:
        record["candidates"] = [commit_info(root, c) for c in result.candidates]
        record["note"] = "some commits cannot run the failing step alone"
    if result.control_flaked:
        record["control"]["flaked"] = True
        record["note"] = "; ".join(filter(None, [record.get("note"), f"the control run of {step} on "
                                  f"{green[:12]} failed once and passed when run again"]))


def note_flake(record: dict, kind: str) -> None:
    """Count the failing step in the flake ledger, which is what makes a step `chronic`."""
    record.setdefault("flaky_steps", []).append(gate_flakes.flaky_step(record["failed_step"], record,
                                                                       record.get("load"), kind))


def settle_recheck(root: Path, record: dict, result: Search) -> None:
    """Write what the last runs, on the commit before the suspect and on the suspect, decided.

    A step that fails on the commit before it, where it passed earlier in this search, is recorded as
    `host` and not as `flaky`: both blame nobody, count toward `chronic` and leave the last green main
    where it is, but a `flaky` pass is closed while a `host` run is done again after
    `HOST_RETRY_SECONDS`, and the steps after the failing one have not run on this head. Both keep the
    commit as `suspect`: where to start on a step that becomes `chronic`."""
    step = record["failed_step"]
    record["recheck"] = [{"sha": commit, "result": outcome} for commit, outcome in result.recheck.items()]
    if not result.suspect:
        return
    suspect, (parent, before) = commit_info(root, result.suspect), next(iter(result.recheck.items()))
    named = f"{suspect['sha'][:12]} ({suspect['subject']})"
    if before == BAD:
        record["suspect"], record["result"] = suspect, HOST_RESULT
        note_flake(record, gate_flakes.FAILED_ON_GREEN)
        text = (f"step {step} also fails on {parent[:12]}, the commit before {named}, where it passed earlier in "
                "this search: the host or a flaky test, not a commit, so nothing is reverted")
    elif result.recheck.get(result.suspect) == GOOD:
        record["suspect"], record["result"] = suspect, "flaky"
        note_flake(record, gate_flakes.PASSED_ON_RERUN)
        text = (f"step {step} passed when run once more on {named}, where the search ended: it is flaky, no "
                "commit is blamed, and the steps after it have not run on this commit")
    else:
        record["candidates"] = [suspect]
        where = parent[:12] if before != GOOD else named
        text = (f"the search ended at {named}, but the last run of step {step} on {where} says nothing (it could "
                "not run, or the host was busy), so the commit is not confirmed and is not reverted")
    record["note"] = "; ".join(filter(None, [record.get("note"), text]))


def clear_culprit(record: dict, load: Load | None) -> None:
    """The search ended at a commit that cannot reach the failing step: the failure is the host's. The
    commit stays in the record as `cleared`, with the load of the host after the search."""
    commit, step = record.pop("culprit"), record["failed_step"]
    record["cleared"], record["result"] = commit, HOST_RESULT
    if load is not None:
        record["load_after_search"] = load.as_record()
    record["note"] = "; ".join(filter(None, [
        record.get("note"), f"the search ended at {commit['sha'][:12]} ({commit['subject']}), which changes "
        f"nothing that step {step} is built from: the step failed there on the code it passed on before, so the "
        "failure is the host's or the environment's, no commit is blamed and nothing is reverted"
        + (f" ({load.describe()} after the search)" if load is not None else "")]))


def run_unrun_steps(worktree: Path, base: str | None, record: dict, log: Path, scratch: Path,
                    command: list[str], remote: Remote | None,
                    areas: dict[str, str] | None = None) -> int:
    """The gate stops at its first failure: run the steps it never reached, add their times to the
    record, and set `failed_step` to the one that fails. UNSUPPORTED_STEP_EXIT when the run cannot
    say which steps it left out (the gate cannot list its steps, or the run left no step times)."""
    rest = gate_flakes.unrun_steps(areas or gate_step_areas(worktree, command), record["steps"])
    if rest is None:
        return UNSUPPORTED_STEP_EXIT
    if not rest:
        return 0
    ran = {step["id"] for step in record["steps"]}
    # A prerequisite that already ran is not taken again: its check would compare nothing.
    selection = ",".join(dict.fromkeys(i for r in rest for i in step_with_prerequisites(r).split(",")
                                       if i == r or i not in ran))
    later = scratch / "after-failure.json"
    later.unlink(missing_ok=True)
    code = run_gate(worktree, base, selection, log, later, command, remote)
    try:
        record["steps"] += json.loads(later.read_text())["latest"]["steps"]
    except (OSError, ValueError, KeyError):
        pass  # a gate that ran no step has no timings; the exit code says so
    if code and code not in INFRASTRUCTURE_EXITS:
        record["failed_step"] = failing_step(log, later, last=True)
    return code


def settle_missing_measurement(worktree: Path, base: str | None, record: dict, log: Path,
                               scratch: Path, command: list[str], remote: Remote | None) -> int:
    """Run what the editor check hid. 0 when all passed: the run is `needs-measurement`."""
    editor_hash = check_editor_performance.editor_tree_hash(worktree)  # before any probe moves HEAD
    code = run_unrun_steps(worktree, base, record, log, scratch, command, remote)
    if code in INFRASTRUCTURE_EXITS:
        raise InfrastructureError(f"the steps after {EDITOR_STEP} could not run (exit {code}); see {log}")
    if code:
        return code
    record.update(result=NEEDS_MEASUREMENT, editor_tree_hash=editor_hash, note=(
        f"no valid VM1 measurement of editor tree {editor_hash}: measure it on VM1 and pass the "
        "report with --editor-meter; every other step passed, and nothing is reverted"))
    return 0
