#!/usr/bin/env python3
"""The checks an agent runs before it pushes: the failures the merge gate kept catching.

    uv run python scripts/agent_precheck.py [--quick] [--pr-text FILE]

No build, no restricted vocabulary needed. When there is one (FORBIDDEN_TERMS, else the file of
`git config soyeht.vocabularyFile`, default ~/.config/soyeht/forbidden-terms.txt) it is used, and
`git config --bool soyeht.requireVocabulary true` makes a missing one a failure. In order:

1. `git fetch origin main`: the ratchets compare with the merge-base and fail without it.
2. The cheap `always` checks of the gate. The list is read from `check_all.sh --list --tier
   fast` and each step runs through `check_all.sh --only ID`, so the commands live in one place
   and a new `always` check joins the precheck by being added to the gate. That includes its
   `:unit` steps, whatever changed: many of those tests read the sources of the engine and the
   apps, so a change to a source can fail them. The unit steps of the `gate_scripts` area join
   when the gate lists them (a script changed), and the slow ones among them (`SLOW_UNITS`) only
   when the script they test, or the test, changed.
3. The commit messages of `BASE..HEAD` (and `--pr-text FILE`, the title and body you are about
   to give `gh pr create`) for AI attribution; with the vocabulary, the full scan too. The same
   text is the event of the gate steps, so its `Verification change:` and `Test growth
   allowance:` lines count. The step `hardening:test-growth` prints the net test code lines of
   the change against the limit of 400.
4. `swift format lint --strict` on the changed `.swift` files (line length is 100).
5. `contracts/generate.py --check` and the contracts unit tests, which prove every design
   token against the commit generated before the Mac used them (a new Mac token goes in
   `ADDED_AFTER_GENERATION` of `contracts/test_design_tokens_mac.py`).
6. `check_quality.py`, last: its duplication scan takes minutes. `--quick` leaves it out.

Every failing check is reported, not only the first. Exit code 1 when any failed, 2 when the
precheck itself could not run. The merge gate is `check_all.sh --tier fast`; this is not a
substitute for it, only what to run first.

The checks of 2 to 5 run several at a time: 4, or `SOYEHT_PRECHECK_JOBS` (a whole number from 1
to 16; anything else is an error). The report keeps the order above, each check's output whole. With 1
they run one after another. The checks of `RUN_ALONE` run after the others, one at a time, and
those of `NOT_TOGETHER` never beside each other.
"""

from __future__ import annotations

import argparse
import itertools
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import threading
import time
from collections.abc import Callable, Iterator
from concurrent.futures import ThreadPoolExecutor
from contextlib import contextmanager, nullcontext
from dataclasses import dataclass
from pathlib import Path

import gate_timings
from forbidden_terms import VocabularyMissing, load_vocabulary
from gate_base import BaseError, resolve_base

ROOT = Path(__file__).resolve().parents[1]
CHECK_ALL = ROOT / "scripts" / "check_all.sh"
STEP_LINE = re.compile(r"^(\w+)\s+(both|full|fast)\s+(\S+)\s*$")
# `step always both ID uv run python -m unittest discover -s scripts -p 'test_x.py'`
# The unit tests of the gate scripts are the `gate_scripts` area, listed when a script changed.
CHEAP_AREAS = ("always", "gate_scripts")
UNIT_STEP = re.compile(r"^\s*step\s+(?:always|gate_scripts)\s+\S+\s+(\S+)\s+.*-p\s+'(test_\w+\.py)'",
                       re.MULTILINE)
IMPORT = re.compile(r"^\s*(?:import|from)\s+(\w+)", re.MULTILINE)
# The directories the gate's `swift:format-lint` step lints (Package.swift and the generated
# Swift are not among them and fail `--strict`).
FORMAT_STEP = re.compile(r"^\s*step\s+swift_format\s+\S+\s+swift:format-lint\s+swift format lint --strict "
                         r"--recursive (.+)$", re.MULTILINE)
# Unit steps that build repositories and take from several seconds to minutes: they run only when the
# script they test, or a module that script imports (at any depth), changed. The other unit steps run
# whenever the gate lists them. The area of a step says what can break it, so an `always` step is never here:
# its test may read any file of the repository.
SLOW_UNITS = ("post-merge:unit", "post-merge-editor:unit", "post-merge-flakes:unit",
              "post-merge-remote:unit", "post-merge-halves:unit", "post-merge-load:unit",
              "post-merge-control:unit", "main-watch:unit", "main-watch-baseline:unit")
GATE_TOOLING = ("scripts/", ".githooks/")
FETCH_TIMEOUT_SECONDS = 60
# The checks that are not run as cheap steps: the precheck does them itself, or last.
OWN_STEPS = ("forbidden-terms:scan",)
QUALITY_STEP = "quality:check"
JOBS_ENV = "SOYEHT_PRECHECK_JOBS"
DEFAULT_JOBS = 4
# The longest check sets the wall time long before this many; each one started beyond the cores only
# slows tests that have deadlines of their own.
MAX_JOBS = 16
# Checks that never run beside another one, each with its reason. They close the report.
RUN_ALONE = {
    QUALITY_STEP: "its scan runs many processes under a deadline, and `quality:unit` and `quality-ratchet:unit` "
                  "install the same jscpd",
    "contracts:unit": "in a clone without the commit its token tests compare with, it fetches it into the repository",
}
# Checks that never run beside each other, though they do beside the rest, each with its reason.
NOT_TOGETHER = {
    "quality:unit": "in a fresh checkout it installs the duplication scanner under scripts/quality",
    "quality-ratchet:unit": "the same install into the same folder, which `npm ci` empties first",
}
# Started before the others, though reported in their place: with the vocabulary, the scan of the whole
# tree is the longest check, and the end would wait for it alone if it started where it is listed.
START_FIRST = ("messages",)
# What a passing step says that an author wants to see before the push: the test code the change
# adds against the limit of `growth_gate.py` and the allowance that covers it, the tests the change
# removes, the steps it changes and the weakening a `Verification change:` line waives.
SHOWN_WHEN_OK = ("check-test-growth: test code lines", "check-test-growth: allowance",
                 "check-verification-not-weakened: removed test")
SHOWN_ENDINGS = ("(waived)", "changed its command")
TIMINGS = ROOT / ".cache" / "agent-precheck-timings.json"
FAILURE_TAIL_LINES = 40


@dataclass
class Result:
    name: str
    ok: bool
    seconds: float
    output: str = ""
    rerun: str = ""  # the command that runs this check alone


def run(arguments: list[str], env: dict | None = None,
        timeout: float | None = None) -> subprocess.CompletedProcess:
    return subprocess.run(arguments, cwd=ROOT, capture_output=True, text=True,
                          env={**os.environ, **(env or {})}, timeout=timeout)


def git(*arguments: str) -> str:
    result = run(["git", *arguments])
    if result.returncode:
        raise RuntimeError(f"git {' '.join(arguments)}: {result.stderr.strip()}")
    return result.stdout


def parallel_jobs(environment=os.environ) -> int:
    """How many checks run at a time."""
    value = environment.get(JOBS_ENV)
    if value is None:
        return DEFAULT_JOBS
    if not (value.isascii() and value.isdigit() and 1 <= int(value) <= MAX_JOBS):
        raise RuntimeError(f"{JOBS_ENV} must be a whole number from 1 to {MAX_JOBS}, not {value!r}")
    return int(value)


def fetch_main() -> str | None:
    """Fetch origin/main; the warning when that was not possible (an old base still works)."""
    try:
        result = run(["git", "fetch", "origin", "main"], timeout=FETCH_TIMEOUT_SECONDS)
        problem = result.stderr.strip() if result.returncode else None
    except subprocess.TimeoutExpired:
        problem = f"timed out after {FETCH_TIMEOUT_SECONDS}s"
    if problem is None:
        return None
    if run(["git", "rev-parse", "--verify", "--quiet", "origin/main"]).returncode:
        raise RuntimeError(f"cannot fetch origin/main and none is known: {problem}")
    return "could not fetch origin/main; comparing with the one fetched earlier"


def changed_files(base: str) -> list[str]:
    """Paths changed since `base`: commits, staged and unstaged work, and untracked files."""
    tracked = git("diff", "--name-only", "--no-renames", base).splitlines()
    untracked = git("ls-files", "--others", "--exclude-standard").splitlines()
    return sorted(set(tracked) | set(untracked))


def listed_steps(base: str) -> list[tuple[str, str]]:
    """(area, id) of the gate's steps for the fast tier, from `check_all.sh --list`."""
    result = run(["bash", str(CHECK_ALL), "--list", "--tier", "fast", "--base", base])
    if result.returncode:
        raise RuntimeError(f"check_all.sh --list failed: {result.stderr.strip()}")
    return [(m[1], m[3]) for line in result.stdout.splitlines() if (m := STEP_LINE.match(line))]


def unit_tests(check_all_text: str) -> dict[str, str]:
    """step id -> test file, for every `always`/`gate_scripts` step that runs one test file."""
    return {step_id: test for step_id, test in UNIT_STEP.findall(check_all_text)}


def import_closure(test: str, read=lambda path: path.read_text()) -> set[str]:
    """File names of `scripts/<test>` and of every script module it imports, at any depth."""
    found, pending = set(), [test]
    while pending:
        name = pending.pop()
        if name in found:
            continue
        try:
            text = read(ROOT / "scripts" / name)
        except OSError:
            continue  # not a module of scripts/ (a library), or a test that cannot be read
        found.add(name)
        pending.extend(f"{module}.py" for module in IMPORT.findall(text))
    return found


def affected_by(test: str, changed: list[str], read=lambda path: path.read_text()) -> bool:
    """Whether a change reaches the gate script tested by `scripts/<test>`.

    The test file, a script module it imports at any depth, or a file it names (check_all.sh,
    a baseline) counts."""
    names = {Path(path).name for path in changed if path.startswith(GATE_TOOLING)}
    closure = import_closure(test, read)
    if not closure:
        return True  # a test that cannot be read cannot be ruled out
    try:
        text = read(ROOT / "scripts" / test)
    except OSError:
        return True
    return bool(names & closure) or any(name in text for name in names if not name.endswith(".py"))


def select_steps(steps: list[tuple[str, str]], units: dict[str, str], changed: list[str],
                 read=lambda path: path.read_text()) -> tuple[list[str], list[str], bool]:
    """(cheap step ids, contracts step ids, whether quality:check is listed), in gate order."""
    cheap, contracts, quality = [], [], False
    for area, step_id in steps:
        if area not in CHEAP_AREAS or step_id in OWN_STEPS:
            continue
        if step_id == QUALITY_STEP:
            quality = True
        elif step_id.startswith("contracts:"):
            contracts.append(step_id)
        elif step_id not in SLOW_UNITS or affected_by(units[step_id], changed, read):
            cheap.append(step_id)
    return cheap, contracts, quality


def timed(name: str, arguments: list[str], env: dict | None = None, rerun: str = "") -> Result:
    started = time.monotonic()
    result = run(arguments, env)
    return Result(name, result.returncode == 0, time.monotonic() - started,
                  result.stdout + result.stderr, rerun or " ".join(arguments))


@contextmanager
def pull_request_event(texts: list[Path]):
    """The text you will give `gh pr create` as an event file, which the gate's steps read for the
    lines of a body (a `Verification change:` or a `Test growth allowance:`); None without text."""
    if not texts:
        yield None
        return
    with tempfile.TemporaryDirectory() as directory:
        event = Path(directory) / "event.json"
        body = "\n".join(path.read_text() for path in texts)
        event.write_text(json.dumps({"pull_request": {"body": body}}))
        yield event


@contextmanager
def step_timings(step_ids: list[str], workers: int) -> Iterator[Callable[[str], Path]]:
    """The timings file of each of `step_ids`. `check_all.sh` rewrites the file it is given with no
    lock, so calls that run together each get their own, added to `TIMINGS` in order at the end."""
    if workers == 1:
        yield lambda step_id: TIMINGS
        return
    with tempfile.TemporaryDirectory() as directory:
        def own(step_id: str) -> Path:
            return Path(directory) / f"{step_id.replace(':', '_')}.json"

        try:
            yield own
        finally:
            keep_timings([(step_id, own(step_id)) for step_id in step_ids])


def keep_timings(parts: list[tuple[str, Path]]) -> None:
    """Add the timings each call left to `TIMINGS`. They are bookkeeping: a failure to keep them is a
    warning, as it is in `check_all.sh`, and never the outcome of the run."""
    lost = []
    for step_id, part in parts:
        try:
            if not part.exists():
                continue  # a step that never started
            entry = gate_timings.load(part)["latest"]
            gate_timings.finalize(entry["steps"], entry["tier"], entry["exit_code"], " ".join(entry["areas"]),
                                  TIMINGS, time.time())
        except Exception as error:  # noqa: BLE001 - whatever is wrong with a file, the checks' outcome stands
            lost.append(f"{step_id} ({type(error).__name__}: {error})")
    if lost:
        print(f"precheck: warning: the timings of {len(lost)} checks were not kept, first {lost[0]}", flush=True)


def gate_step(step_id: str, event: Path | None = None, timings: Path = TIMINGS) -> Result:
    # check_all.sh asks for the vocabulary on any run; the steps chosen here never read it.
    env = {"SOYEHT_GATE_TIMINGS": str(timings)}
    # With a vocabulary from the file too, the run is a real one: only no list at all skips.
    # A required-but-missing list is left for check_all.sh to refuse.
    try:
        listed = bool(load_vocabulary(os.environ))
    except VocabularyMissing:
        listed = True
    if not listed:
        env["SOYEHT_SKIP_FORBIDDEN_TERMS"] = "1"
    event_arguments = ["--event-file", str(event)] if event else []
    return timed(step_id, ["bash", str(CHECK_ALL), "--only", step_id, *event_arguments], env,
                 rerun=f"bash scripts/check_all.sh --only {step_id}")


def message_checks(base: str, pr_text: list[Path]) -> list[Result]:
    scanner = [sys.executable, str(ROOT / "scripts" / "forbidden_terms.py")]
    texts = [argument for path in pr_text for argument in ("--text-file", str(path))]
    results = [timed("forbidden-terms:messages",
                     [*scanner, "--messages-only", "--base", base, *texts])]
    # The same lookup as the pre-push hook: FORBIDDEN_TERMS, else the vocabulary file, and a
    # failure when `soyeht.requireVocabulary` is true and there is none. The scanner repeats the
    # lookup itself; the terms are never printed or passed on here.
    try:
        found = bool(load_vocabulary(os.environ))
    except VocabularyMissing as error:
        return [*results, Result("forbidden-terms:vocabulary", False, 0.0, str(error),
                                 "git config --get soyeht.requireVocabulary")]
    if found:
        results.append(timed("forbidden-terms:scan", [*scanner, "--base", base, *texts]))
    return results


def format_roots(check_all_text: str) -> list[str]:
    """The directories the gate's `swift:format-lint` step lints, read from check_all.sh."""
    found = FORMAT_STEP.search(check_all_text)
    return found[1].split() if found else []


def swift_format(changed: list[str], roots: list[str]) -> list[Result]:
    files = [path for path in changed
             if path.endswith(".swift") and path.startswith(tuple(f"{root}/" for root in roots))
             and (ROOT / path).is_file()]
    if not files:
        return []
    if shutil.which("swift") is None:
        return [Result("swift-format", True, 0.0, "skipped: no `swift` on PATH")]
    return [timed("swift-format", ["swift", "format", "lint", "--strict", *files])]


def report(result: Result) -> None:
    mark = "ok  " if result.ok else "FAIL"
    print(f"precheck: {mark} {result.name} ({result.seconds:.1f}s)", flush=True)
    if not result.ok:
        lines = result.output.rstrip().splitlines()
        for line in lines[-FAILURE_TAIL_LINES:]:
            print(f"    {line}")
        if result.rerun:
            print(f"    rerun: {result.rerun}")
    elif result.output.startswith("skipped"):
        print(f"    {result.output}")
    else:
        for line in result.output.splitlines():
            if line.startswith(SHOWN_WHEN_OK) or line.endswith(SHOWN_ENDINGS):
                print(f"    {line}")


def in_order(jobs: list[tuple[str, Callable[[], list[Result]]]], workers: int) -> Iterator[Result]:
    """The results of the (name, job) pairs in the order of the list, `workers` of the jobs running
    at a time. With one, or for a name of `RUN_ALONE`, a job starts only when the report before it
    is out, so nothing else is running. No two jobs of `NOT_TOGETHER` run at once. Once a job cannot
    run (it raises), no job listed after it starts."""
    one_of_them = threading.Lock()
    could_not_run: list[int] = []  # positions in `jobs`

    def in_the_pool(position: int, name: str, job: Callable[[], list[Result]]) -> Callable[[], list[Result]]:
        def attempt() -> list[Result]:
            with one_of_them if name in NOT_TOGETHER else nullcontext():
                if could_not_run and position > min(could_not_run):
                    return []  # never reported: the job that raised is listed, and raises here, before it
                try:
                    return job()
                except BaseException:
                    could_not_run.append(position)
                    raise

        return attempt

    for alone, group in itertools.groupby(enumerate(jobs), key=lambda entry: entry[1][0] in RUN_ALONE):
        if alone or workers == 1:
            for _, (_, job) in group:
                yield from job()
            continue
        listed = list(group)
        pool = ThreadPoolExecutor(max_workers=workers)
        try:
            futures = {position: pool.submit(in_the_pool(position, name, job))
                       for position, (name, job) in sorted(listed, key=lambda entry: entry[1][0] not in START_FIRST)}
            for position, _ in listed:
                yield from futures[position].result()
        finally:
            pool.shutdown(cancel_futures=True)


def checks(cheap: list[str], contracts: list[str], with_quality: bool, base: str,
           changed: list[str], pr_text: list[Path], roots: list[str], workers: int) -> Iterator[Result]:
    """The checks in the order they are reported, each given as soon as it and those before it
    have run."""
    last = [QUALITY_STEP] if with_quality else []
    with pull_request_event(pr_text) as event, step_timings([*cheap, *contracts, *last], workers) as timings:
        def steps(step_ids: list[str]) -> list[tuple[str, Callable[[], list[Result]]]]:
            return [(step_id, lambda step_id=step_id: [gate_step(step_id, event, timings(step_id))])
                    for step_id in step_ids]

        yield from in_order([*steps(cheap),
                             ("messages", lambda: message_checks(base, pr_text)),
                             ("swift-format", lambda: swift_format(changed, roots)),
                             *steps(contracts), *steps(last)], workers)


def main(argv: list[str] | None = None) -> int:
    """Exit 0 when every check passed, 1 when one failed, 2 when the precheck could not run."""
    try:
        return run_precheck(argv)
    except (RuntimeError, BaseError) as error:
        print(f"precheck: {error}", file=sys.stderr)
    except Exception as error:  # noqa: BLE001 - an unexpected failure is not a failed check
        print(f"precheck: unexpected {type(error).__name__}: {error}", file=sys.stderr)
    return 2


def run_precheck(argv: list[str] | None) -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawTextHelpFormatter)
    parser.add_argument("--quick", action="store_true",
                        help="leave out check_quality.py (its duplication scan takes minutes)")
    parser.add_argument("--pr-text", type=Path, action="append", default=[], metavar="FILE",
                        help="the title and body you will give `gh pr create`: scanned for attribution, and read for\n"
                             "the `Verification change:` and `Test growth allowance:` lines")
    arguments = parser.parse_args(argv)
    workers = parallel_jobs()
    warning = fetch_main()
    base = resolve_base(ROOT)
    changed = changed_files(base)
    gate_text = CHECK_ALL.read_text()
    steps = listed_steps(base)
    if not any(area == "always" for area, _ in steps):
        raise RuntimeError("no `always` step parsed from `check_all.sh --list`; has its format changed?")
    roots = format_roots(gate_text)
    if not roots:
        raise RuntimeError("no directories parsed from the swift:format-lint step of check_all.sh")
    cheap, contracts, quality = select_steps(steps, unit_tests(gate_text), changed)
    if warning:
        print(f"precheck: warning: {warning}")
    print(f"precheck: base {base[:12]}, {len(changed)} changed files", flush=True)
    results: list[Result] = []
    for outcome in checks(cheap, contracts, quality and not arguments.quick, base, changed,
                          arguments.pr_text, roots, workers):
        report(outcome)
        results.append(outcome)
    failed = [result.name for result in results if not result.ok]
    if failed:
        print(f"precheck: FAILED: {', '.join(failed)}")
        return 1
    print("precheck: passed" + (" (check_quality skipped)" if arguments.quick else "")
          + "; the merge gate is still `check_all.sh --tier fast`")
    return 0


if __name__ == "__main__":
    sys.exit(main())
