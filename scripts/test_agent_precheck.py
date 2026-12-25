"""The agent precheck takes its steps from check_all.sh and reports every failure."""

from __future__ import annotations

import contextlib
import io
import json
import os
import subprocess
import tempfile
import threading
import time
import unittest
from pathlib import Path
from unittest import mock

import agent_precheck
import gate_timings
from forbidden_terms import VocabularyMissing
from test_forbidden_terms import setUpModule  # noqa: F401 - no test reads the developer's vocabulary
from agent_precheck import (
    CHECK_ALL, DEFAULT_JOBS, JOBS_ENV, MAX_JOBS, QUALITY_STEP, Result, affected_by, checks, format_roots,
    import_closure, in_order, keep_timings, main, parallel_jobs, report, select_steps, unit_tests,
)

BASE = "a" * 40
STEPS = [
    ("gate_scripts", "post-merge:unit"),
    ("always", "forbidden-terms:unit"),
    ("always", "forbidden-terms:scan"),
    ("always", "layers:unit"),
    ("always", "layers:check"),
    ("always", "quality:check"),
    ("always", "contracts:generate-check"),
    ("always", "contracts:unit"),
    ("engine", "engine:fmt"),
    ("swift_format", "swift:format-lint"),
]
UNITS = {
    "post-merge:unit": "test_post_merge.py",
    "forbidden-terms:unit": "test_forbidden_terms.py",
    "layers:unit": "test_check_layers.py",
}
TEXTS = {
    "test_post_merge.py": "import post_merge\n",
    "post_merge.py": "from gate_base import main_checkout\nimport json\n",
    "gate_base.py": "import re\n",
    "test_forbidden_terms.py": "from forbidden_terms import main\n",
    "forbidden_terms.py": "import os\n",
    "test_check_layers.py": "from check_layers import LAYERS\nimport gate_plan\n",
    "check_layers.py": "import tomllib\n",
    "gate_plan.py": "import gate_base\n",
}


def read(path: Path) -> str:
    if path.name not in TEXTS:
        raise FileNotFoundError(path)
    return TEXTS[path.name]


class SelectionTests(unittest.TestCase):
    def test_every_always_step_of_the_gate_is_in_the_precheck_or_named_as_left_out(self):
        text = CHECK_ALL.read_text()
        listed = [(line.split()[1], line.split()[3]) for line in text.splitlines()
                  if line.startswith(("step always ", "step gate_scripts "))]
        units = unit_tests(text)
        self.assertIn("forbidden-terms:unit", units)
        everything = ["scripts/" + path.name for path in (agent_precheck.ROOT / "scripts").glob("*.py")]
        cheap, contracts, quality = select_steps(listed, units, everything, lambda path: path.read_text())
        chosen = set(cheap) | set(contracts)
        left_out = set(agent_precheck.OWN_STEPS) | {agent_precheck.QUALITY_STEP}
        self.assertTrue(quality)
        self.assertIn("gate_scripts", {area for area, _ in listed})
        for _, step_id in listed:
            with self.subTest(step=step_id):
                self.assertEqual(step_id in chosen, step_id not in left_out)

    def test_each_unit_step_names_a_test_file_that_exists(self):
        for step_id, test in unit_tests(CHECK_ALL.read_text()).items():
            with self.subTest(step=step_id):
                self.assertTrue((agent_precheck.ROOT / "scripts" / test).is_file())

    def test_the_scan_and_quality_are_not_cheap_steps_and_quick_units_run_with_gate_tooling(self):
        cheap, contracts, quality = select_steps(STEPS, UNITS, ["scripts/forbidden_terms.py"], read)
        self.assertEqual(cheap, ["forbidden-terms:unit", "layers:unit", "layers:check"])
        self.assertEqual(contracts, ["contracts:generate-check", "contracts:unit"])
        self.assertTrue(quality)

    def test_a_workflow_or_hook_change_runs_the_quick_unit_steps(self):
        for path in (".github/workflows/gate.yml", ".githooks/pre-push", "scripts/check_all.sh"):
            with self.subTest(path=path):
                cheap, _, _ = select_steps(STEPS, UNITS, [path], read)
                self.assertIn("layers:unit", cheap)
                self.assertNotIn("post-merge:unit", cheap)

    def test_a_slow_unit_step_runs_for_a_module_it_imports_at_any_depth(self):
        for changed in (["scripts/test_post_merge.py"], ["scripts/post_merge.py"], ["scripts/gate_base.py"]):
            with self.subTest(changed=changed):
                cheap, _, _ = select_steps(STEPS, UNITS, changed, read)
                self.assertIn("post-merge:unit", cheap)
        cheap, _, _ = select_steps(STEPS, UNITS, ["scripts/gate_plan.py"], read)
        self.assertNotIn("post-merge:unit", cheap)

    def test_the_import_closure_is_transitive_and_leaves_libraries_out(self):
        self.assertEqual(import_closure("test_post_merge.py", read),
                         {"test_post_merge.py", "post_merge.py", "gate_base.py"})

    def test_a_file_the_test_names_counts_and_an_unreadable_test_cannot_be_ruled_out(self):
        texts = {"test_gate_list.py": "ROOT / 'scripts/check_all.sh'"}
        self.assertTrue(affected_by("test_gate_list.py", ["scripts/check_all.sh"],
                                    lambda path: texts[path.name]))
        self.assertTrue(affected_by("test_missing.py", [], mock.Mock(side_effect=OSError)))

    def test_a_change_to_a_source_runs_every_unit_step_but_the_slow_ones(self):
        cheap, _, _ = select_steps(STEPS, UNITS, ["engine/soyeht-web/src/lib.rs"], read)
        self.assertEqual(cheap, ["forbidden-terms:unit", "layers:unit", "layers:check"])

    def test_every_always_unit_step_runs_whatever_changed(self):
        # `gate-plan:unit` and `gate-vectors:unit` scan the sources for reads that leave a crate: a
        # source that adds one passed every precheck and failed the gate.
        text = CHECK_ALL.read_text()
        units = unit_tests(text)
        always = [("always", line.split()[3]) for line in text.splitlines() if line.startswith("step always ")]
        expected = {step_id for _, step_id in always if step_id in units}
        self.assertLessEqual({"gate-plan:unit", "gate-vectors:unit"}, expected)
        for changed in (["engine/soyeht-web/src/lib.rs"], ["apps/shared/Sources/A.swift"], ["docs/a.md"], []):
            with self.subTest(changed=changed):
                cheap, _, _ = select_steps(always, units, changed)
                self.assertEqual(expected - set(cheap), set())

    def test_the_slow_units_are_steps_that_only_a_script_can_break(self):
        text = CHECK_ALL.read_text()
        units = unit_tests(text)
        areas = {words[3]: words[1] for words in map(str.split, text.splitlines()) if words[:1] == ["step"]}
        for step_id in agent_precheck.SLOW_UNITS:
            self.assertIn(step_id, units)  # select_steps looks up its test file
            self.assertEqual(areas.get(step_id), "gate_scripts", step_id)


@mock.patch.dict(os.environ, {JOBS_ENV: "4"})  # not the developer's own value
class RunTests(unittest.TestCase):
    def run_main(self, *arguments, failing=(), base=BASE, fetch=None, listed=None):
        output = io.StringIO()
        with (mock.patch.dict(os.environ, {JOBS_ENV: "4"}),
              mock.patch.object(agent_precheck, "fetch_main", return_value=fetch),
              mock.patch.object(agent_precheck, "resolve_base", return_value=base),
              mock.patch.object(agent_precheck, "changed_files", return_value=["a.swift"]),
              mock.patch.object(agent_precheck, "listed_steps", return_value=listed or STEPS),
              mock.patch.object(agent_precheck, "gate_step",
                                side_effect=lambda step_id, event=None, timings=None:
                                Result(step_id, step_id not in failing, 0.1, "boom\n")),
              mock.patch.object(agent_precheck, "message_checks", return_value=[Result("msgs", True, 0.1)]),
              mock.patch.object(agent_precheck, "swift_format", return_value=[Result("swift", True, 0.1)]),
              contextlib.redirect_stdout(output)):
            code = main(list(arguments))
        return code, output.getvalue()

    def test_every_failure_is_reported_not_only_the_first(self):
        code, output = self.run_main(failing=("layers:unit", "contracts:unit"))
        self.assertEqual(code, 1)
        self.assertIn("FAILED: layers:unit, contracts:unit", output)
        self.assertIn("    boom", output)

    def test_all_green_passes_and_quick_leaves_quality_out(self):
        code, output = self.run_main()
        self.assertEqual((code, "quality:check" in output), (0, True))
        code, output = self.run_main("--quick")
        self.assertEqual((code, "quality:check" in output), (0, False))
        self.assertIn("check_quality skipped", output)

    def test_a_precheck_that_cannot_resolve_its_base_exits_two(self):
        errors = io.StringIO()
        with (mock.patch.object(agent_precheck, "fetch_main", side_effect=RuntimeError("no origin")),
              contextlib.redirect_stderr(errors)):
            self.assertEqual(main([]), 2)
        self.assertIn("no origin", errors.getvalue())

    def test_a_list_with_no_always_step_is_a_failure_to_run_not_a_pass(self):
        errors = io.StringIO()
        with contextlib.redirect_stderr(errors):
            code, _ = self.run_main(listed=[("engine", "engine:fmt")])
        self.assertEqual(code, 2)
        self.assertIn("no `always` step parsed", errors.getvalue())

    def test_an_unexpected_exception_exits_two(self):
        errors = io.StringIO()
        with (mock.patch.object(agent_precheck, "fetch_main", side_effect=FileNotFoundError("git")),
              contextlib.redirect_stderr(errors)):
            self.assertEqual(main([]), 2)
        self.assertIn("unexpected FileNotFoundError", errors.getvalue())

    def test_a_failure_prints_the_command_that_reruns_it(self):
        output = io.StringIO()
        with contextlib.redirect_stdout(output):
            report(Result("layers:check", False, 1.0, "bad\n", "bash scripts/check_all.sh --only layers:check"))
        self.assertIn("    rerun: bash scripts/check_all.sh --only layers:check", output.getvalue())

    def test_a_failed_fetch_with_an_older_origin_is_a_warning(self):
        code, output = self.run_main(fetch="could not fetch origin/main")
        self.assertEqual(code, 0)
        self.assertIn("warning: could not fetch", output)


def job(name, body=lambda: None):
    def run():
        body()
        return [Result(name, True, 0.0)]
    return name, run


class ParallelTests(unittest.TestCase):
    def test_four_checks_run_at_a_time_unless_the_variable_says_otherwise(self):
        self.assertEqual((DEFAULT_JOBS, parallel_jobs({})), (4, 4))
        self.assertEqual([parallel_jobs({JOBS_ENV: value}) for value in ("1", "7", "16")], [1, 7, MAX_JOBS])

    def test_a_value_that_is_not_a_number_of_checks_is_an_error_and_never_unset(self):
        for value in ("", "0", "-1", "four", "1.5", " 4", "+4", "\u00b2", str(MAX_JOBS + 1), "1000"):
            with self.subTest(value=value):
                errors = io.StringIO()
                with (mock.patch.dict(os.environ, {JOBS_ENV: value}),
                      mock.patch.object(agent_precheck, "fetch_main") as fetch,
                      contextlib.redirect_stderr(errors)):
                    self.assertEqual(main([]), 2)
                fetch.assert_not_called()
                self.assertIn(f"{JOBS_ENV} must be a whole number from 1 to {MAX_JOBS}", errors.getvalue())

    def test_the_report_keeps_the_order_of_the_checks_when_they_end_in_another(self):
        ended = [threading.Event() for _ in range(4)]
        order = []

        def ends_after(index):
            if index < 3:
                self.assertTrue(ended[index + 1].wait(10))  # the next one ends first
            order.append(index)
            ended[index].set()

        jobs = [job(str(index), lambda index=index: ends_after(index)) for index in range(4)]
        self.assertEqual([result.name for result in in_order(jobs, 4)], ["0", "1", "2", "3"])
        self.assertEqual(order, [3, 2, 1, 0])

    def test_two_checks_that_share_an_install_never_run_together_and_the_others_run_beside_them(self):
        first, second = list(agent_precheck.NOT_TOGETHER)
        inside, overlaps, other_ran = threading.Event(), [], threading.Event()

        def holds():
            inside.set()
            self.assertTrue(other_ran.wait(10))  # a check of neither runs while this one does
            overlaps.append(inside.is_set())
            inside.clear()

        def follows():
            overlaps.append(inside.is_set())

        def other():
            self.assertTrue(inside.wait(10))
            other_ran.set()

        list(in_order([job(first, holds), job(second, follows), job("other", other)], 3))
        self.assertEqual(overlaps, [True, False])

    def test_the_checks_kept_apart_are_steps_of_the_gate(self):
        listed = {words[3] for words in map(str.split, CHECK_ALL.read_text().splitlines()) if words[:1] == ["step"]}
        for step_id in (*agent_precheck.NOT_TOGETHER, *agent_precheck.RUN_ALONE):
            self.assertIn(step_id, listed)

    def test_the_message_checks_start_first_and_are_reported_in_their_place(self):
        messages_started = threading.Event()

        def waits_for_messages():
            self.assertTrue(messages_started.wait(10))

        # Two workers, and two checks listed before the messages that end only once those started.
        jobs = [job("a", waits_for_messages), job("b", waits_for_messages), job("messages", messages_started.set)]
        self.assertEqual([result.name for result in in_order(jobs, 2)], ["a", "b", "messages"])

    def test_no_more_checks_run_at_a_time_than_asked(self):
        together = threading.Barrier(2, timeout=10)
        lock, running, peak = threading.Lock(), [], []

        def body():
            with lock:
                running.append(1)
                peak.append(len(running))
            together.wait()
            with lock:
                running.pop()

        self.assertEqual(len(list(in_order([job(str(index), body) for index in range(6)], 2))), 6)
        self.assertEqual(max(peak), 2)

    def test_with_one_each_check_starts_after_the_report_before_it_in_the_callers_thread(self):
        events = []
        jobs = [job(name, lambda name=name: events.append((name, threading.current_thread()))) for name in "abc"]
        for result in in_order(jobs, 1):
            events.append(("report " + result.name, threading.current_thread()))
        self.assertEqual([name for name, _ in events], ["a", "report a", "b", "report b", "c", "report c"])
        self.assertEqual({thread for _, thread in events}, {threading.current_thread()})

    def test_the_quality_check_starts_only_when_every_other_check_has_ended(self):
        ended = []
        others = [job(str(index), lambda index=index: ended.append(index)) for index in range(8)]
        seen = []
        list(in_order([*others, job(QUALITY_STEP, lambda: seen.append(len(ended)))], 4))
        self.assertEqual(seen, [8])

    def test_a_check_that_cannot_run_stops_the_precheck_and_starts_nothing_more(self):
        raising = threading.Event()
        started, reported = [], []

        def still_running():
            self.assertTrue(raising.wait(10))
            time.sleep(1)  # holds its worker while the other one meets every job left

        def broken():
            raising.set()
            raise FileNotFoundError("bash")

        jobs = [job("before", still_running), job("broken", broken),
                *(job(str(index), lambda index=index: started.append(index)) for index in range(50)),
                job(QUALITY_STEP, lambda: started.append("quality"))]
        with self.assertRaises(FileNotFoundError):
            for result in in_order(jobs, 2):
                reported.append(result.name)
        self.assertEqual((started, reported), ([], ["before"]))

    def test_the_checks_listed_before_one_that_cannot_run_still_run_and_are_reported(self):
        raised = threading.Event()
        reported = []

        def broken():
            raised.set()
            raise FileNotFoundError("git")

        jobs = [job("a", lambda: self.assertTrue(raised.wait(10))), job("b"), job("messages", broken), job("after")]
        with self.assertRaises(FileNotFoundError):
            for result in in_order(jobs, 2):  # `messages` starts first
                reported.append(result.name)
        self.assertEqual(reported, ["a", "b"])

    def test_a_failing_check_in_the_middle_is_reported_in_its_place_and_the_rest_still_run(self):
        steps = [("always", f"s{index}:check") for index in range(9)]
        code, output = RunTests().run_main(listed=steps, failing=("s4:check",))
        self.assertEqual(code, 1)
        marks = [line.split()[1:3] for line in output.splitlines()
                 if line.startswith(("precheck: ok", "precheck: FAIL "))]
        self.assertEqual([name for _, name in marks], [*(step for _, step in steps), "msgs", "swift"])
        self.assertEqual([mark for mark, _ in marks].count("FAIL"), 1)
        self.assertIn("precheck: FAILED: s4:check\n", output)
        self.assertIn("s4:check (0.1s)\n    boom", output)

    def planned(self, changed: list[str], jobs: int) -> list[str]:
        """The checks the precheck reports, in order, for a change of `changed`: the gate's own list
        and selection, with nothing run."""
        with tempfile.TemporaryDirectory() as directory:
            files = Path(directory) / "changed.txt"
            files.write_text("".join(f"{path}\n" for path in changed))
            output = io.StringIO()
            with (mock.patch.dict(os.environ, {"SOYEHT_GATE_FILES_FROM": str(files), JOBS_ENV: str(jobs)}),
                  mock.patch.object(agent_precheck, "fetch_main", return_value=None),
                  mock.patch.object(agent_precheck, "resolve_base", return_value=BASE),
                  mock.patch.object(agent_precheck, "changed_files", return_value=changed),
                  mock.patch.object(agent_precheck, "gate_step",
                                    side_effect=lambda step_id, event=None, timings=None: Result(step_id, True, 0.0)),
                  mock.patch.object(agent_precheck, "message_checks", return_value=[Result("messages", True, 0.0)]),
                  mock.patch.object(agent_precheck, "swift_format",
                                    return_value=[Result("swift-format", True, 0.0)]),
                  contextlib.redirect_stdout(output)):
                self.assertEqual(main([]), 0, output.getvalue())
        return [line.split()[2] for line in output.getvalue().splitlines() if line.startswith("precheck: ok")]

    def test_several_at_a_time_runs_the_checks_one_at_a_time_runs_in_the_same_order(self):
        changes = {"scripts": "scripts/post_merge.py", "engine": "engine/soyeht-web/src/lib.rs",
                   "shared": "apps/shared/Sources/SoyehtClient/AgentPaneTicker.swift",
                   "documents": "docs/adr/0089-fast-gate-before-merge-full-gate-after.md"}
        units = unit_tests(CHECK_ALL.read_text())
        planned = {}
        listed = [line.split() for line in CHECK_ALL.read_text().splitlines() if line.startswith("step ")]
        for name, path in changes.items():
            with self.subTest(change=name):
                planned[name] = self.planned([path], 1)
                self.assertEqual(self.planned([path], 4), planned[name])
                gate_scripts = ("gate_scripts",) if name == "scripts" else ()
                areas = [(words[1], words[3]) for words in listed if words[1] in ("always", *gate_scripts)]
                cheap, contracts, _ = select_steps(areas, units, [path])
                self.assertEqual(planned[name], [*cheap, "messages", "swift-format", *contracts, QUALITY_STEP])
        self.assertIn("post-merge:unit", planned["scripts"])
        self.assertEqual(planned["engine"], planned["shared"])
        self.assertEqual(planned["engine"], planned["documents"])

    def test_checks_that_run_together_each_keep_their_timings_in_the_order_of_the_report(self):
        steps = [f"s{index}:check" for index in range(8)]
        together = threading.Barrier(4, timeout=10)
        files = []

        def gate(name, arguments, env=None, rerun=""):
            """What `check_all.sh --only` does to the file it is given: read it, then rewrite it."""
            path = Path(env["SOYEHT_GATE_TIMINGS"])
            files.append(path)
            if name != QUALITY_STEP:
                together.wait()
            gate_timings.finalize([{"id": name, "area": "always", "seconds": 1.0, "status": 0}], f"only:{name}", 0,
                                  "always", path, 0.0)
            return Result(name, True, 1.0)

        with tempfile.TemporaryDirectory() as directory:
            timings = Path(directory) / "timings.json"
            with (mock.patch.object(agent_precheck, "TIMINGS", timings),
                  mock.patch.object(agent_precheck, "timed", side_effect=gate),
                  mock.patch.object(agent_precheck, "message_checks", return_value=[]),
                  contextlib.redirect_stdout(io.StringIO())):
                list(checks(steps, [], True, BASE, [], [], [], 4))
            history = json.loads(timings.read_text())["history"]
        self.assertEqual([run["tier"] for run in history], [f"only:{step}" for step in [*steps, QUALITY_STEP]])
        self.assertEqual(len(set(files)), 9)


class TimingsTests(unittest.TestCase):
    """The timings are bookkeeping: whatever is wrong with a file, the run keeps its outcome."""

    ENTRY = {"latest": {"steps": [{"id": "a:check", "area": "always", "seconds": 1.0, "status": 0}],
                        "tier": "only:a:check", "exit_code": 0, "areas": ["always"]}, "history": []}

    def keep(self, contents: list[str | None], target) -> str:
        """Run `keep_timings` on one file per content (None: no file) with `TIMINGS` at `target(dir)`."""
        output = io.StringIO()
        with tempfile.TemporaryDirectory() as directory:
            parts = []
            for index, content in enumerate(contents):
                part = Path(directory) / f"{index}.json"
                if content is not None:
                    part.write_text(content)
                parts.append((f"s{index}:check", part))
            self.target = target(Path(directory))
            with (mock.patch.object(agent_precheck, "TIMINGS", self.target),
                  contextlib.redirect_stdout(output)):
                keep_timings(parts)
            if self.target.is_file():
                self.kept = len(json.loads(self.target.read_text())["history"])
        return output.getvalue()

    def test_a_missing_file_is_a_step_that_never_started_and_says_nothing(self):
        self.assertEqual(self.keep([None, json.dumps(self.ENTRY)], lambda directory: directory / "t.json"), "")
        self.assertEqual(self.kept, 1)

    def test_a_broken_file_or_one_without_a_key_is_a_warning_and_the_others_are_kept(self):
        for broken in ("{", "[]", '{"latest": {"tier": "x"}, "history": []}'):
            with self.subTest(broken=broken):
                output = self.keep([broken, json.dumps(self.ENTRY)], lambda directory: directory / "t.json")
                self.assertIn("precheck: warning: the timings of 1 checks were not kept, first s0:check", output)
                self.assertEqual(self.kept, 1)

    def test_a_file_that_cannot_be_written_is_one_warning(self):
        def a_directory(directory):
            (directory / "t.json").mkdir()
            return directory / "t.json"

        output = self.keep([json.dumps(self.ENTRY)] * 3, a_directory)
        self.assertEqual(output.count("precheck: warning:"), 1)
        self.assertIn("the timings of 3 checks were not kept", output)

    def test_timings_that_cannot_be_written_leave_the_outcome_of_the_run(self):
        def gate(name, arguments, env=None, rerun=""):
            Path(env["SOYEHT_GATE_TIMINGS"]).write_text(json.dumps(self.ENTRY))
            return Result(name, name != "bad:check", 1.0)

        output = io.StringIO()
        with tempfile.TemporaryDirectory() as directory:
            with (mock.patch.object(agent_precheck, "TIMINGS", Path(directory)),
                  mock.patch.object(agent_precheck, "timed", side_effect=gate),
                  mock.patch.object(agent_precheck, "message_checks", return_value=[]),
                  contextlib.redirect_stdout(output)):
                results = list(checks(["good:check", "bad:check"], [], False, BASE, [], [], [], 4))
        self.assertEqual([result.ok for result in results], [True, False])
        self.assertIn("precheck: warning: the timings of 2 checks were not kept", output.getvalue())


class GitTests(unittest.TestCase):
    def test_changes_are_commits_work_and_untracked_files_without_duplicates(self):
        outputs = {"diff": "b.py\na.py\n", "ls-files": "a.py\nnew.swift\n"}
        with mock.patch.object(agent_precheck, "git", side_effect=lambda *args: outputs[args[0]]):
            self.assertEqual(agent_precheck.changed_files(BASE), ["a.py", "b.py", "new.swift"])

    def test_the_lint_roots_are_the_gates_and_exclude_packages_and_generated_swift(self):
        roots = format_roots(CHECK_ALL.read_text())
        self.assertEqual(roots, ["apps/shared/Sources", "apps/shared/Tests", "apps/dictation/Sources",
                                 "apps/dictation/Tests", "apps/mac/Sources", "apps/ios/Sources"])

    def test_swift_format_runs_on_existing_changed_swift_files_of_the_gates_roots_only(self):
        roots = ["apps/shared/Sources", "apps/mac/Sources"]
        linted = "apps/shared/Sources/SoyehtClient/AgentPaneTicker.swift"
        self.assertTrue((agent_precheck.ROOT / linted).is_file())
        not_linted = ["apps/shared/Package.swift", "contracts/swift/Sources/SoyehtProtocol/Generated.swift",
                      "apps/ios/Sources/Gone.swift", "x.py", "apps/shared/SourcesExtra/A.swift"]
        with (mock.patch.object(agent_precheck, "timed", return_value=Result("swift-format", True, 0)) as timed,
              mock.patch.object(agent_precheck.shutil, "which", return_value="/usr/bin/swift")):
            agent_precheck.swift_format(not_linted, roots)
            timed.assert_not_called()
            agent_precheck.swift_format([*not_linted, linted], roots)
            self.assertEqual(timed.call_args.args[1][-1], linted)
        with mock.patch.object(agent_precheck.shutil, "which", return_value=None):
            result = agent_precheck.swift_format([linted], roots)
        self.assertTrue(result[0].ok)
        self.assertIn("skipped", result[0].output)

    def test_a_fetch_that_times_out_is_a_warning_when_an_older_origin_exists(self):
        calls = [subprocess.TimeoutExpired("git", 60), mock.Mock(returncode=0)]
        with mock.patch.object(agent_precheck, "run", side_effect=calls):
            self.assertIn("could not fetch", agent_precheck.fetch_main())
        calls = [subprocess.TimeoutExpired("git", 60), mock.Mock(returncode=1)]
        with mock.patch.object(agent_precheck, "run", side_effect=calls), self.assertRaises(RuntimeError):
            agent_precheck.fetch_main()

    def test_the_vocabulary_scan_joins_the_message_scan_only_when_it_is_supplied(self):
        with mock.patch.object(agent_precheck, "timed", return_value=Result("x", True, 0)) as timed:
            with mock.patch.dict(agent_precheck.os.environ, {"FORBIDDEN_TERMS": ""}):
                self.assertEqual(len(agent_precheck.message_checks(BASE, [Path("pr.md")])), 1)
            self.assertIn("--messages-only", timed.call_args.args[1])
            self.assertIn("pr.md", timed.call_args.args[1])
            with mock.patch.dict(agent_precheck.os.environ, {"FORBIDDEN_TERMS": "term"}):
                self.assertEqual(len(agent_precheck.message_checks(BASE, [])), 2)

    def test_the_vocabulary_comes_from_the_shared_lookup_not_only_the_environment(self):
        with mock.patch.object(agent_precheck, "timed", return_value=Result("x", True, 0)), \
                mock.patch.object(agent_precheck, "load_vocabulary", return_value={"term"}) as lookup:
            self.assertEqual(len(agent_precheck.message_checks(BASE, [])), 2)
        lookup.assert_called_once_with(agent_precheck.os.environ)

    def test_a_gate_step_is_skipped_for_the_vocabulary_only_when_there_is_no_list_at_all(self):
        outcomes = ((dict(return_value={"term"}), False), (dict(return_value=set()), True),
                    (dict(side_effect=VocabularyMissing("required")), False))
        for lookup, skips in outcomes:
            with self.subTest(lookup=lookup), mock.patch.object(
                    agent_precheck, "timed", return_value=Result("x", True, 0)) as timed, \
                    mock.patch.object(agent_precheck, "load_vocabulary", **lookup):
                agent_precheck.gate_step("layers:check")
            self.assertEqual("SOYEHT_SKIP_FORBIDDEN_TERMS" in timed.call_args.args[2], skips)

    def test_a_required_vocabulary_that_is_missing_fails_the_precheck_without_a_term(self):
        error = VocabularyMissing("no restricted vocabulary: `soyeht.requireVocabulary` is true")
        with mock.patch.object(agent_precheck, "timed", return_value=Result("x", True, 0)), \
                mock.patch.object(agent_precheck, "load_vocabulary", side_effect=error):
            results = agent_precheck.message_checks(BASE, [])
        self.assertEqual([result.ok for result in results], [True, False])
        self.assertEqual(results[1].name, "forbidden-terms:vocabulary")
        self.assertIn("requireVocabulary", results[1].output)


    def test_the_pull_request_text_reaches_the_gate_steps_and_the_growth_line_is_shown(self):
        with agent_precheck.pull_request_event([]) as event:
            self.assertIsNone(event)
        with tempfile.TemporaryDirectory() as directory:
            text = Path(directory) / "body.md"
            text.write_text("Test growth allowance: 650 lines because the new frames need them\n")
            with agent_precheck.pull_request_event([text]) as event:
                body = json.loads(event.read_text())["pull_request"]["body"]
                with mock.patch.object(agent_precheck, "timed", return_value=Result("x", True, 0)) as timed:
                    agent_precheck.gate_step("hardening:test-growth", event)
        self.assertIn("Test growth allowance: 650 lines", body)
        self.assertEqual(timed.call_args.args[1][-2:], ["--event-file", str(event)])
        shown = io.StringIO()
        with contextlib.redirect_stdout(shown):
            report(Result("g", True, 0.1, "other\ncheck-test-growth: test code lines base=1 head=9 net=+8 limit=400\n"
                                   "check-verification-not-weakened: removed test a.rs::gone\n"
                                   "check-verification-not-weakened: step a:one left the fast tier (waived)\n"
                                   "check-test-growth: allowance of 401 lines: the frames need them\n"))
        for shown_line in ("net=+8 limit=400", "removed test a.rs::gone", "left the fast tier (waived)",
                           "allowance of 401 lines"):
            self.assertIn(shown_line, shown.getvalue())
        self.assertNotIn("other", shown.getvalue())


if __name__ == "__main__":
    unittest.main()
