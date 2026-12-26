"""The Mac-only run: which steps it takes, and a result file that no revert reads."""

import contextlib
import io
import json
import os
import unittest
from pathlib import Path
from unittest import mock

import post_merge
import post_merge_hosts
import post_merge_mac
import test_gate_list as gate_list
from gate_worktree import WORKTREE_PREFIX, InfrastructureError
from test_post_merge_fixtures import FAKE_ONLY_ARGUMENTS, FAKE_RECORD_STEP, SyntheticRepositoryCase

STEPS = {"always": ("unit",),
         "engine": ("engine:clippy", "engine:clippy-contract-checks", "engine:build", "engine:test", "security:fuzz"),
         "e2e": ("engine:build-product", "engine:build-test-engine", "e2e:tcc-snapshot", "e2e:core", "e2e:tcc-check"),
         "swift": ("sw",)}
MAC = [step for step in (*STEPS["engine"], *STEPS["e2e"]) if step != "security:fuzz"]
# A stand-in with the steps above: those of FAKE_FAIL fail, FAKE_INFRA_AFTER makes every run after the
# first unable to start, and the guard says that it skipped a source when FAKE_NO_ACCESS is set.
FAKE_MAC_GATE = ("#!/bin/bash\n" + FAKE_ONLY_ARGUMENTS + "if ((list)); then cat <<'STEPS'\n"
                 + "".join(f"{area} both {step}\n" for area, steps in STEPS.items() for step in steps)
                 + r"""STEPS
exit 0; fi
echo "$PWD $only" >> "$FAKE_TRACE"
[[ -z "${FAKE_INFRA:-}" ]] || exit 71
[[ -z "${FAKE_INFRA_AFTER:-}" || ! -e ran ]] || exit 71
touch ran
[[ -z "${FAKE_NO_ACCESS:-}" ]] || echo "tcc_guard: TCC database unreadable (denied); record check skipped"
[[ -z "${FAKE_NO_LOG:-}" ]] || echo "tcc_guard: unified log unreadable (denied); request check skipped"
steps=""
for id in """ + " ".join(step for steps in STEPS.values() for step in steps) + r"""; do
    [[ ",$only," == *",$id,"* ]] || continue
    status=0; [[ ",${FAKE_FAIL:-}," != *",$id,"* ]] || status=1
""" + FAKE_RECORD_STEP)


class MacStepsTests(unittest.TestCase):
    def test_the_run_takes_the_suites_with_the_guard_and_what_the_engine_answers_differently(self):
        areas = {step: area for area, _, step in gate_list.gate_steps()}
        full = {step: areas[step] for step in gate_list.listed_steps("full", gate_list.ENGINE_CORE)}
        chosen = post_merge_mac.mac_steps(full)
        self.assertEqual([step for step in chosen if full[step] != "e2e"],
                         ["engine:clippy", "engine:clippy-contract-checks", "engine:build", "engine:test"])
        self.assertEqual([step for step in chosen if full[step] == "e2e"],
                         [step for step in full if full[step] == "e2e"])
        suites = [step for step in chosen if step.startswith("e2e:")]
        self.assertEqual((suites[0], suites[-1]), ("e2e:tcc-snapshot", "e2e:tcc-check"))
        self.assertGreater(len(suites), 2)
        # Nothing that the run after a merge does on this machine already.
        self.assertLessEqual(set(chosen.values()), set(post_merge_hosts.REMOTE_AREAS))

    def test_a_gate_without_one_of_the_steps_is_an_error(self):
        areas = {step: area for area, steps in STEPS.items() for step in steps}
        self.assertEqual(list(post_merge_mac.mac_steps(areas)), MAC)
        for missing in ("engine:test", *STEPS["e2e"]):
            areas.pop(missing)
        with self.assertRaisesRegex(InfrastructureError, "engine:test"):
            post_merge_mac.mac_steps(areas)
        with self.assertRaisesRegex(InfrastructureError, "area e2e"):
            post_merge_mac.mac_steps({**areas, "engine:test": "engine"})


class MacRunTests(SyntheticRepositoryCase):
    FILES = {"scripts/check_all.sh": FAKE_MAC_GATE, "a": "1"}

    def setUp(self):
        super().setUp()
        self.trace = self.root.parent / "trace"
        self.enterContext(mock.patch.object(post_merge_mac, "on_a_mac", return_value=True))
        self.enterContext(mock.patch.dict(os.environ, {"FAKE_TRACE": str(self.trace)}))
        os.environ.pop("FORBIDDEN_TERMS")  # no step of this run scans for them

    def run_mac(self, *extra: str, **environment: str) -> tuple[int, str]:
        output = io.StringIO()
        with mock.patch.dict(os.environ, environment), contextlib.redirect_stdout(output), \
                contextlib.redirect_stderr(output):
            code = self.run_main(self.shas[-1], "--mac", *extra)
        return code, output.getvalue()

    def result(self) -> dict:
        return json.loads((self.health / "mac.json").read_text())

    def runs(self) -> list[list[str]]:
        return [line.split()[1].split(",") for line in self.trace.read_text().splitlines()]

    def test_a_green_run_writes_its_own_file_and_nothing_a_revert_reads(self):
        self.assertEqual(self.run_mac()[0], 0)
        self.assertEqual(self.runs(), [MAC])
        result = self.result()
        self.assertEqual((result["sha"], result["result"], result["failed_steps"], result["not_run"], result["unchecked"]),
                         (self.shas[-1], "pass", [], [], []))
        self.assertEqual([step["id"] for step in result["steps"]], MAC)
        log = Path(result["log"])
        self.assertEqual(json.loads(log.with_suffix(".json").read_text()), result)
        self.assertEqual({path.name for path in self.health.iterdir()}, {"mac", "mac.json", post_merge_mac.LOCK_FILE})
        self.assertEqual(list(self.scratch.iterdir()), [])

    def test_a_failed_step_is_named_and_hides_none_of_the_others(self):
        code, output = self.run_mac(FAKE_FAIL="engine:clippy,e2e:core")
        self.assertEqual(code, 1)
        result = self.result()
        self.assertEqual((result["result"], result["failed_steps"], result["not_run"]),
                         ("fail", ["engine:clippy", "e2e:core"], []))
        self.assertEqual([step["id"] for step in result["steps"]], MAC)
        # Each step ran once: a guard that is run again without the suites compares nothing.
        self.assertEqual(self.runs(), [MAC, MAC[1:], ["e2e:tcc-check"]])
        for text in ("engine:clippy, e2e:core", result["log"]):
            self.assertIn(text, output)
        self.assertFalse({"latest.json", "last_green.json", "flakes.json", f"{self.shas[-1]}.json"}
                         & {path.name for path in self.health.iterdir()})

    def test_what_reads_a_failed_build_is_not_judged(self):
        self.assertEqual(self.run_mac(FAKE_FAIL="engine:build,engine:build-product")[0], 1)
        result = self.result()
        self.assertEqual(result["failed_steps"], ["engine:build", "engine:build-product"])
        self.assertEqual(result["not_run"], ["engine:test", "e2e:core"])

    def test_a_gate_that_cannot_run_records_nothing_but_keeps_a_failure_it_found(self):
        code, output = self.run_mac(FAKE_INFRA="1")
        self.assertEqual((code, (self.health / "mac.json").exists()), (2, False))
        self.assertIn("nothing was recorded", output)
        self.assertEqual(self.run_mac(FAKE_FAIL="engine:clippy", FAKE_INFRA_AFTER="1")[0], 1)
        self.assertEqual((self.result()["failed_steps"], self.result()["not_run"]), (["engine:clippy"], MAC[1:]))
        self.assertIn("could not run", self.result()["note"])

    def test_a_guard_that_could_not_read_a_source_is_said(self):
        code, output = self.run_mac(FAKE_NO_ACCESS="1")
        self.assertEqual((code, len(self.result()["unchecked"])), (0, 1))
        self.assertIn("unchecked: tcc_guard: TCC database unreadable", output)

    def test_a_guard_that_read_neither_source_is_not_a_pass(self):
        code, output = self.run_mac(FAKE_NO_ACCESS="1", FAKE_NO_LOG="1")
        self.assertEqual((code, self.result()["result"], len(self.result()["unchecked"])), (3, "unguarded", 2))
        self.assertIn("NOT A PASS", output)
        self.assertEqual(self.run_mac(FAKE_NO_ACCESS="1", FAKE_NO_LOG="1", FAKE_FAIL="e2e:core")[0], 1)

    def test_a_fetch_that_fails_is_not_a_step_that_failed(self):
        for extra in ([], ["--mac"]):  # the repository has no `origin`
            with self.subTest(extra=extra), contextlib.redirect_stderr(io.StringIO()) as output, \
                    mock.patch.dict(os.environ, {"FORBIDDEN_TERMS": "placeholder"}):
                self.assertEqual(post_merge.main(["--repo", str(self.root), "--health-dir", str(self.health), *extra]), 2)
                self.assertIn("nothing was recorded", output.getvalue())

    def test_it_shares_no_lock_and_no_worktree_with_the_run_after_a_merge(self):
        other = self.scratch / f"{WORKTREE_PREFIX}running"
        other.mkdir()
        kept = self.root.parent / "kept"
        self.health.mkdir()
        with (self.health / post_merge.LOCK_FILE).open("w") as lock:
            post_merge.fcntl.flock(lock, post_merge.fcntl.LOCK_EX)
            self.assertEqual(self.run_mac("--worktree", str(kept))[0], 0)
        self.assertTrue(other.exists())
        self.assertFalse(kept.exists())
        self.assertTrue(kept.with_name("kept-mac").exists())
        with (self.health / post_merge_mac.LOCK_FILE).open("w") as lock:
            post_merge.fcntl.flock(lock, post_merge.fcntl.LOCK_EX)
            self.assertEqual(self.run_mac()[0], post_merge.BUSY_EXIT)

    def test_it_runs_on_a_mac_and_blames_no_commit(self):
        with mock.patch.object(post_merge_mac, "on_a_mac", return_value=False):
            self.assertEqual(self.run_mac()[0], 2)
        for extra in (["--remote", "h", "--remote-root", "/r"], ["--since", "x"], ["--force"], ["--editor-meter", "m"]):
            with self.subTest(extra=extra), self.assertRaises(SystemExit):
                self.run_mac(*extra)


if __name__ == "__main__":
    unittest.main()
