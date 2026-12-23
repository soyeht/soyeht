"""The control run: before any commit is blamed, the failing step runs on the last green main on
this host. A step that fails there too is the host's failure, and the search never starts."""

import calendar
import json
import os
import time
import unittest
from unittest import mock

import gate_flakes
import gate_plan
import post_merge_culprit
import post_merge_gate
import post_merge_hosts
import post_merge_records
from test_post_merge_fixtures import FAKE_GATE, SyntheticRepositoryCase, git


class ControlRunTests(SyntheticRepositoryCase):
    def setUp(self):
        super().setUp()
        self.trace = self.root.parent / "trace.txt"
        self.enterContext(mock.patch.dict(os.environ, {"FAKE_TRACE": str(self.trace)}))
        self.assertEqual(self.run_main(self.shas[0]), 0)  # the last green main
        self.trace.unlink()

    def runs(self):
        """What the gate was run with, each line: the full run, a rerun, the control, each probe."""
        return [line.rsplit("only=", 1)[1].split()[0] for line in self.trace.read_text().splitlines()]

    def run_on_a_broken_host(self, head):
        """The record of a run in which the step fails on every commit: no commit is to blame."""
        with mock.patch.dict(os.environ, {"FAKE_HOST_BROKEN": "1"}):
            self.assertEqual(self.run_main(head), 1)
        record = self.record(head)
        self.assertEqual(record["result"], post_merge_records.HOST_RESULT)
        self.assertNotIn("culprit", record)
        return record

    def test_a_step_that_fails_on_every_commit_is_the_hosts_and_blames_nobody(self):
        self.add("two", {"b": "2"})
        self.add("three", {"c": "3"})
        head = self.add("four", {"d": "4"})
        record = self.run_on_a_broken_host(head)
        self.assertEqual(record["failed_step"], "unit")
        self.assertNotIn("candidates", record)
        self.assertNotIn("recheck", record)
        self.assertEqual([flake["kind"] for flake in record["flaky_steps"]], [gate_flakes.FAILED_ON_GREEN])
        self.assertEqual(record["control"], {"sha": self.shas[0], "result": "bad"})
        self.assertIn(f"fails on the last green main {self.shas[0][:12]} too", record["note"])
        self.assertEqual(len(self.runs()), 4, "the run, its rerun, the control and its rerun: no search")
        self.assertEqual(self.record(self.shas[0])["result"], "pass")
        green = json.loads((self.health / "last_green.json").read_text())
        self.assertEqual(green["sha"], self.shas[0], "a host failure never moves the green marker")
        self.assertIn("the host, not a commit", post_merge_records.report(record))

    def test_a_control_that_fails_once_and_then_passes_still_finds_the_real_culprit(self):
        # The step flakes on the last green commit while a real regression sits in the range.
        once = self.root.parent / "control-once"
        once.write_text("")
        self.add("two", {"b": "2"})
        culprit = self.add("breaks", {"broken": "x"})
        head = self.add("four", {"c": "3"})
        with mock.patch.dict(os.environ, {"FAKE_CONTROL_ONCE": str(once)}):
            self.assertEqual(self.run_main(head), 1)
        record = self.record(head)
        self.assertFalse(once.exists(), "the control failed once")
        self.assertEqual(record["result"], "fail")
        self.assertEqual(record["culprit"]["sha"], culprit)
        self.assertEqual(record["control"], {"sha": self.shas[0], "result": "good", "flaked": True})
        self.assertIn("failed once and passed when run again", record["note"])

    def test_a_single_commit_range_is_probed_too(self):
        head = self.add("breaks", {"broken": "x"})
        self.assertEqual(self.run_main(head), 1)
        record = self.record(head)
        self.assertEqual(record["culprit"]["sha"], head)
        self.assertEqual(record["control"], {"sha": self.shas[0], "result": "good"})
        self.assertEqual(len(self.runs()), 5, "the run, its rerun, the control on the last green, and the recheck")

    def test_a_single_commit_range_is_not_blamed_when_the_host_fails(self):
        head = self.add("only change", {"b": "2"})
        record = self.run_on_a_broken_host(head)
        self.assertEqual(record["control"]["sha"], self.shas[0])

    def test_a_real_culprit_is_still_found_after_the_control_passes(self):
        self.add("two", {"b": "2"})
        culprit = self.add("breaks", {"broken": "x"})
        self.add("four", {"c": "3"})
        head = self.add("five", {"d": "4"})
        self.assertEqual(self.run_main(head), 1)
        record = self.record(head)
        self.assertEqual(record["result"], "fail")
        self.assertEqual(record["culprit"]["sha"], culprit)
        self.assertEqual(record["control"]["result"], "good")
        self.assertGreater(len(self.runs()), 3, "the control, then the binary search")

    def test_the_control_takes_the_prerequisites_of_the_step(self):
        head = self.add("breaks", {"broken": "x"})
        with mock.patch.dict(os.environ, {"FAKE_STEP": "tcc"}), \
                mock.patch.object(post_merge_gate, "PREREQUISITES", {"tcc": ("snap",)}):
            self.assertEqual(self.run_main(head), 1)
        self.assertEqual(self.record(head)["culprit"]["sha"], head)
        # The rerun, the control and the recheck, with the snapshot the step compares with (the run is first).
        self.assertEqual(self.runs()[1:], ["snap,tcc"] * 4)

    def test_a_control_that_cannot_run_blames_nobody(self):
        # The last green commit has a gate without `--only`: the step cannot be run alone there.
        self.add("old gate", {"scripts/check_all.sh": FAKE_GATE.replace("--only", "--o_n_l_y")})
        self.assertEqual(self.run_main(self.shas[-1]), 0)
        self.add("new gate", {"scripts/check_all.sh": FAKE_GATE})
        head = self.add("breaks", {"broken": "x"})
        self.assertEqual(self.run_main(head), 1)
        record = self.record(head)
        self.assertEqual(record["control"], {"sha": self.shas[1], "result": "skip"})
        self.assertNotIn("culprit", record)
        self.assertNotIn("candidates", record)
        self.assertIn("could not be run on the last green main", record["note"])
        self.assertIn("new gate", record["note"], "the commits since stay in the note")
        self.assertIn("breaks", record["note"])
        self.assertEqual(record["result"], "fail")

    def test_a_range_with_no_commit_says_so_and_does_not_claim_there_is_no_green_main(self):
        head = self.add("breaks", {"broken": "x"})
        self.assertEqual(self.run_main(head, "--since", head), 1)
        record = self.record(head)
        self.assertNotIn("no known green main", record["note"])
        self.assertIn("no commit between the last green main", record["note"])
        self.assertNotIn("control", record)

    def test_a_host_run_is_read_again_until_it_is_due_and_then_run_again(self):
        head = self.add("only change", {"b": "2"})
        self.run_on_a_broken_host(head)
        runs = len(self.runs())
        self.assertEqual(self.run_main(head), 0)  # not due: only the record is read
        self.assertEqual(len(self.runs()), runs)
        self.assertEqual(self.record(head)["result"], post_merge_records.HOST_RESULT)
        with mock.patch.object(post_merge_records, "HOST_RETRY_SECONDS", 0):  # due; the host is fixed
            self.assertEqual(self.run_main(head), 0)
        self.assertGreater(len(self.runs()), runs)
        self.assertEqual(self.record(head)["result"], "pass")
        self.assertEqual(self.record(head)["previous"]["result"], post_merge_records.HOST_RESULT)
        self.assertEqual(json.loads((self.health / "last_green.json").read_text())["sha"], head)


class ImpossibleCulpritTests(SyntheticRepositoryCase):
    """The step passes on the last green main and fails on a commit that changes nothing it is built
    from: the host failed it, whatever the search says."""

    FILES = {"scripts/check_all.sh": FAKE_GATE.replace("engine both eng", "timing full eng"), "a": "1"}

    def setUp(self):
        super().setUp()
        load = post_merge_hosts.Load("local", 37.65, 56)
        packages = [gate_plan.Package("soyeht-engine", "engine/soyeht-engine", ())]
        for owner, name, value in ((gate_plan, "read_workspaces", lambda root: (packages, set())),
                                   (post_merge_hosts, "local_load", lambda: load)):
            self.enterContext(mock.patch.object(owner, name, value))
        self.enterContext(mock.patch.dict(os.environ, {"FAKE_STEP": "eng"}))
        self.assertEqual(self.run_main(self.shas[0]), 0)  # the last green main

    def test_a_commit_that_cannot_reach_the_step_makes_it_a_host_failure(self):
        # `broken` under the desktop stands for the noise: the probe fails from this commit on.
        self.write_gate_that_fails_on("apps/desktop/broken")
        blamed = self.add("refuse", {"apps/desktop/broken": "x", "contracts/typescript/a.ts": "1",
                                     "scripts/dead_pub_allowlist.json": "{}", "docs/a.md": "1"})
        head = self.add("next", {"docs/b.md": "1"})
        self.assertEqual(self.run_main(head), 1)
        record = self.record(head)
        self.assertEqual(record["failed_step"], "eng")
        self.assertEqual(record["result"], post_merge_records.HOST_RESULT)
        self.assertNotIn("culprit", record)
        self.assertEqual(record["cleared"]["sha"], blamed)
        self.assertNotIn("recheck", record, "a commit that cannot reach the step is not run again")
        self.assertEqual(record["control"]["result"], "good")
        loads = [record["load"], record["load_after_search"]]
        self.assertEqual(loads, [{"host": "local", "average": 37.65, "cpus": 56}] * 2)
        self.assertIn(f"the search ended at {blamed[:12]} (refuse)", record["note"])
        self.assertIn("the host, not a commit", post_merge_records.report(record))
        self.assertEqual(json.loads((self.health / "last_green.json").read_text())["sha"], self.green)

    def test_a_commit_that_reaches_the_step_is_still_the_culprit(self):
        self.write_gate_that_fails_on("engine/soyeht-engine/broken")
        culprit = self.add("breaks", {"engine/soyeht-engine/broken": "x", "docs/a.md": "1"})
        head = self.add("next", {"docs/b.md": "1"})
        self.assertEqual(self.run_main(head), 1)
        record = self.record(head)
        self.assertEqual((record["result"], record["culprit"]["sha"]), ("fail", culprit))
        self.assertNotIn("cleared", record)

    def write_gate_that_fails_on(self, path):
        gate = self.FILES["scripts/check_all.sh"].replace("[[ -e broken ]]", f"[[ -e {path} ]]")
        self.green = self.add("gate", {"scripts/check_all.sh": gate})
        self.assertEqual(self.run_main(self.green), 0)


class RecheckTests(SyntheticRepositoryCase):
    """Before a commit is blamed the step runs once more on the commit before it, then once more on it."""

    def setUp(self):
        super().setUp()
        self.exits, self.heads = self.root.parent / "exits.txt", self.root.parent / "heads.txt"
        self.enterContext(mock.patch.dict(os.environ, {
            "FAKE_ONLY_EXITS": str(self.exits), "FAKE_SEEDS": str(self.heads)}))
        self.assertEqual(self.run_main(self.shas[0]), 0)  # the last green main
        self.heads.unlink()

    def red_range(self):
        """The last green main, a good commit, the culprit and the head."""
        self.add("two", {"b": "2"})
        self.add("breaks", {"broken": "x"})
        self.add("four", {"c": "3"})

    def judge(self, *exits):
        """The record of the head when the runs of the recheck end with `exits`. The rerun, the control
        and the probes come first, and the commits decide them."""
        self.exits.write_text("".join(f"{code}\n" for code in ("-",) * (len(self.shas)) + exits))
        self.assertEqual(self.run_main(self.shas[-1]), 1)
        return self.record(self.shas[-1])

    def ran_on(self):
        return [self.shas.index(line.split()[0]) for line in self.heads.read_text().splitlines()]

    def chronic_kinds(self):
        return [(flake["step"], flake["kind"]) for flake in gate_flakes.read_ledger(self.health)["flakes"]]

    def assert_blames_nobody(self, record, result):
        self.assertEqual(record["result"], result)
        self.assertNotIn("culprit", record)
        self.assertEqual(json.loads((self.health / "last_green.json").read_text())["sha"], self.shas[0])

    def test_a_pass_before_the_commit_and_a_failure_on_it_name_the_culprit(self):
        self.red_range()
        record = self.judge()
        self.assertEqual((record["result"], record["culprit"]["sha"]), ("fail", self.shas[2]))
        self.assertEqual(self.ran_on(), [3, 3, 0, 1, 2, 1, 2], "run, rerun, control, two probes, recheck")
        self.assertEqual(record["recheck"], [{"sha": self.shas[1], "result": "good"},
                                             {"sha": self.shas[2], "result": "bad"}])
        self.assertEqual(self.chronic_kinds(), [])

    def test_a_failure_before_the_commit_is_the_hosts_or_a_flaky_tests(self):
        self.red_range()
        record = self.judge(1)
        self.assert_blames_nobody(record, post_merge_records.HOST_RESULT)
        self.assertNotIn("candidates", record)
        self.assertEqual(record["suspect"]["sha"], self.shas[2])
        self.assertEqual(self.ran_on()[-1], 1, "the commit itself is not run again")
        self.assertIn(f"also fails on {self.shas[1][:12]}, the commit before {self.shas[2][:12]}", record["note"])
        self.assertIn("the host or a flaky test, not a commit", post_merge_records.report(record))
        self.assertEqual(self.chronic_kinds(), [("unit", gate_flakes.FAILED_ON_GREEN)])
        warning = gate_plan.main_health_warning(self.health)
        self.assertTrue(warning.startswith("NOTE:"), "main is not red for the areas the step covers")

    def test_a_pass_on_the_commit_is_a_flake(self):
        self.red_range()
        record = self.judge(0, 0)
        self.assert_blames_nobody(record, "flaky")
        self.assertNotIn("candidates", record)
        self.assertEqual(record["suspect"]["sha"], self.shas[2])
        self.assertIn(f"passed when run once more on {self.shas[2][:12]}", record["note"])
        self.assertNotIn("flaked earlier in this run", record["note"])
        self.assertEqual(self.chronic_kinds(), [("unit", gate_flakes.PASSED_ON_RERUN)])

    def assert_leaves_a_candidate(self, record, asked):
        self.assert_blames_nobody(record, "fail")
        self.assertEqual([c["sha"] for c in record["candidates"]], [self.shas[2]])
        self.assertNotIn("suspect", record)
        self.assertIn(f"on {self.shas[asked][:12]}", record["note"])
        self.assertIn("is not reverted", record["note"])
        self.assertEqual(self.chronic_kinds(), [])

    def test_a_gate_that_cannot_run_before_the_commit_leaves_a_candidate(self):
        # The probe before it failed a step: its step times must not make this exit code a failed step.
        self.red_range()
        self.assert_leaves_a_candidate(self.judge(71), 1)

    def test_a_gate_that_cannot_run_on_the_commit_leaves_a_candidate(self):
        self.red_range()
        self.assert_leaves_a_candidate(self.judge(0, 71), 2)

    def test_the_only_commit_since_the_last_green_main_is_checked_again_too(self):
        head = self.add("only change", {"broken": "x"})
        record = self.judge()
        self.assertEqual(record["culprit"]["sha"], head)
        self.assertEqual(self.ran_on(), [1, 1, 0, 0, 1], "run, rerun, control, then the recheck")

    def test_the_only_commit_is_not_blamed_when_the_host_recovered_or_broke_since(self):
        self.add("only change", {"broken": "x"})
        self.assert_blames_nobody(self.judge(0, 0), "flaky")
        self.add("next", {"b": "2"})
        self.exits.write_text("-\n-\n-\n1\n")  # rerun, control, the probe of the first commit, its parent
        self.assertEqual(self.run_main(self.shas[-1]), 1)
        self.assert_blames_nobody(self.record(self.shas[-1]), post_merge_records.HOST_RESULT)

    def test_a_merge_commit_is_compared_with_the_main_line_before_it(self):
        git(self.root, "checkout", "-q", "-b", "side")
        side = self.add("side", {"broken": "x"})
        git(self.root, "checkout", "-q", "main")
        before = self.add("two", {"b": "2"})
        git(self.root, "merge", "-q", "--no-ff", "-m", "merge side", "side")
        self.shas.append(git(self.root, "rev-parse", "HEAD"))
        self.assertEqual(self.run_main(self.shas[-1]), 1)
        record = self.record(self.shas[-1])
        self.assertEqual(record["culprit"]["sha"], self.shas[-1])
        self.assertEqual([run["sha"] for run in record["recheck"]], [before, self.shas[-1]])
        self.assertNotIn(self.shas.index(side), self.ran_on())

    def test_a_rerun_that_passes_checks_nothing_again(self):
        self.red_range()
        self.exits.write_text("0\n")
        self.assertEqual(self.run_main(self.shas[-1]), 1)
        record = self.record(self.shas[-1])
        self.assertNotIn("recheck", record)
        self.assertNotIn("control", record)
        self.assertEqual(set(self.ran_on()), {3})

    def test_ambiguous_commits_are_not_checked_again(self):
        search = post_merge_culprit.find_culprit(["c0", "c1"], lambda commit: post_merge_culprit.SKIP)
        self.assertEqual((search.culprit, search.recheck), (None, {}))


class HostRetryTests(unittest.TestCase):
    def test_only_a_host_record_is_due_and_only_after_the_wait(self):
        started = "2026-11-10T10:00:00Z"
        origin = calendar.timegm(time.strptime(started, "%Y-%m-%dT%H:%M:%SZ"))
        record = {"result": post_merge_records.HOST_RESULT, "started_at": started}
        wait = post_merge_records.HOST_RETRY_SECONDS
        self.assertFalse(post_merge_records.host_retry_due(record, origin + wait - 1))
        self.assertTrue(post_merge_records.host_retry_due(record, origin + wait))
        self.assertTrue(post_merge_records.host_retry_due({"result": post_merge_records.HOST_RESULT}, origin))
        for result in ("fail", "flaky", "pass"):
            self.assertFalse(post_merge_records.host_retry_due({**record, "result": result}, origin + 10 * wait))


if __name__ == "__main__":
    unittest.main()
