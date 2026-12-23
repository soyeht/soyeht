"""The quality baseline is lowered after the merge (ADR 0221): the run records what its check
measured, and the watch sets the file to it through a pull request of its own. The gate and `gh`
are the stand-ins of `test_main_watch.py`; no scanner runs here."""

import json
import os
import unittest
from pathlib import Path
from unittest import mock

import main_watch
import main_watch_baseline
import post_merge
import quality_core
from test_check_quality import CENTRAL_ZEROES, empty_measurement
from test_main_watch import FAKE_GH, WatchCase
from test_post_merge_fixtures import FAKE_GATE, git

FILE = quality_core.BASELINE_NAME
# The stand-in gate leaves the measurement in the file FAKE_MEASURED names, as `quality:check` does.
MEASURING_GATE = FAKE_GATE.replace(
    'timings="${SOYEHT_GATE_TIMINGS:?}"\n',
    'timings="${SOYEHT_GATE_TIMINGS:?}"\n'
    '[[ -z "${FAKE_MEASURED:-}" ]] || { mkdir -p .cache; printf \'{"commit":"%s","baseline":%s}\' '
    '"$(git rev-parse HEAD)" "$(cat "$FAKE_MEASURED")" > .cache/quality-measured.json; }\n',
)
LISTING_GH = FAKE_GH.replace(
    'case "$1 $2" in\n',
    'case "$1 $2" in\n    "pr list") cat "$FAKE_GH_DIR/open.json" 2>/dev/null || echo "[]" ;;\n'
    '    "pr close") ;;\n',
)


def baseline(clones: int, lines: int) -> dict:
    measured = quality_core.baseline_from_measurement(empty_measurement())
    measured["central_objects"] = dict(CENTRAL_ZEROES)
    measured["duplication"]["engine"] = {"clones": clones, "duplicated_lines": lines}
    return measured


def text(data: dict) -> str:
    return json.dumps(data, indent=2, sort_keys=True) + "\n"


class LoweringCase(WatchCase):
    def setUp(self):
        super().setUp()
        self.gh.write_text(LISTING_GH)
        self.land("the baseline", {"scripts/check_all.sh": MEASURING_GATE, FILE: text(baseline(5, 50))})
        self.measured_file = self.base / "measured.json"
        environment = mock.patch.dict(os.environ, {"FAKE_MEASURED": str(self.measured_file)})
        environment.start()
        self.addCleanup(environment.stop)
        self.measure(3, 40)

    def measure(self, clones, lines):
        self.measured_file.write_text(json.dumps(baseline(clones, lines)))

    def commands(self):
        return [" ".join(call.split()[:2]) for call in self.gh_calls()]

    def origin_file(self):
        return git(self.origin, "show", f"refs/heads/main:{FILE}") + "\n"

    def open_pull_requests(self, *branches, fork=False):
        listed = [{"headRefName": branch, "url": "https://example.test/pull/5",
                   "isCrossRepository": fork} for branch in branches]
        (self.gh_dir / "open.json").write_text(json.dumps(listed))

    def lower(self, **record):
        record = {"sha": self.origin_head(), "result": "pass", **record}
        return main_watch_baseline.lower(self.root, record, True, [str(self.gh)], self.scratch)


class LoweringTests(LoweringCase):
    def test_a_green_run_records_the_measurement_and_lowers_the_file_once(self):
        head = self.origin_head()
        self.assertEqual(self.watch("--apply"), 0)
        record = json.loads((self.health / f"{head}.json").read_text())
        self.assertEqual(record["quality_baseline"], baseline(3, 40))
        self.assertEqual(self.commands(), ["pr list", "pr create", "pr merge"])
        self.assertEqual((self.gh_dir / "changes.txt").read_text().split(), ["M", FILE])
        self.assertEqual(self.origin_file(), text(baseline(3, 40)))
        self.assertIn(head, (self.gh_dir / "body.txt").read_text())
        self.assertEqual(self.origin_branches(), ["main"], "the branch is deleted after the merge")
        self.assertEqual(git(self.root, "branch", "--list", "main-watch/*"), "")
        status = self.status()
        lowering = status["baseline"]
        self.assertEqual((lowering["state"], lowering["entries"]), ("merged", 2))
        # The lowered head is the measured tree with the lowering alone: no run of its own.
        self.assertEqual(lowering["covered"], self.origin_head())
        self.assertEqual(status["last_sha"], self.origin_head())
        self.assertEqual(self.watch("--apply"), 0)
        self.assertEqual(self.status()["result"], "idle")
        self.assertEqual(len(self.gh_calls()), 3)

    def test_the_run_after_a_lowering_finds_nothing_left_to_lower(self):
        self.assertEqual(self.watch("--apply"), 0)
        git(self.root, "pull", "-q", "origin", "main")
        self.land("two", {"b": "2"})
        self.assertEqual(self.watch("--apply"), 0)
        self.assertIsNone(self.status()["baseline"])
        self.assertEqual(len(self.gh_calls()), 3)

    def test_dry_run_is_the_default_and_lowers_nothing(self):
        head = self.origin_head()
        self.assertEqual(self.watch(), 0)
        self.assertEqual(self.status()["baseline"]["state"], "planned")
        self.assertEqual((self.gh_calls(), self.origin_head()), ([], head))
        self.assertEqual(self.watch("--apply"), 0)  # the later --apply reads the record and acts
        self.assertEqual(self.status()["baseline"]["state"], "merged")

    def test_a_dry_run_that_is_told_to_lower_lowers_and_reverts_nothing(self):
        self.assertEqual(self.watch("--lower-baseline"), 0)
        status = self.status()
        self.assertEqual(status["baseline"]["state"], "merged")
        self.assertEqual((status["last_sha"], status["head"]), (self.origin_head(), self.origin_head()))
        git(self.root, "pull", "-q", "origin", "main")
        head = self.land("breaks the unit step", {"broken": "x"})
        self.assertEqual(self.watch("--dry-run", "--lower-baseline"), main_watch.RED_EXIT)
        self.assertEqual(self.status()["revert"]["state"], "planned")
        self.assertEqual(self.origin_head(), head)

    def test_a_second_pull_request_is_not_opened_while_one_is_open(self):
        head = self.origin_head()
        self.open_pull_requests("someone/else", main_watch_baseline.BRANCH_PREFIX + head[:12])
        self.assertEqual(self.watch("--apply"), 0)
        lowering = self.status()["baseline"]
        self.assertEqual(lowering["state"], "skipped")
        self.assertIn("https://example.test/pull/5", lowering["reason"])
        self.assertEqual((self.commands(), self.origin_head()), (["pr list"], head))
        self.assertEqual(self.status()["last_sha"], head)

    def test_a_lowering_made_for_another_main_is_closed_and_a_new_one_made(self):
        stale = main_watch_baseline.BRANCH_PREFIX + "0123456789ab"
        git(self.root, "push", "-q", "origin", f"HEAD:refs/heads/{stale}")
        self.open_pull_requests(stale)
        self.assertEqual(self.watch("--apply"), 0)
        self.assertEqual(self.commands(), ["pr list", "pr close", "pr create", "pr merge"])
        self.assertEqual(self.status()["baseline"]["state"], "merged")
        self.assertEqual(self.origin_branches(), ["main"])

    def test_a_branch_of_a_fork_is_not_ours_to_close_or_to_wait_for(self):
        self.open_pull_requests(main_watch_baseline.BRANCH_PREFIX + "0123456789ab", fork=True)
        self.assertEqual(self.watch("--apply"), 0)
        self.assertEqual(self.commands(), ["pr list", "pr create", "pr merge"])

    def test_the_branch_of_a_pull_request_closed_by_hand_is_replaced(self):
        branch = main_watch_baseline.BRANCH_PREFIX + self.origin_head()[:12]
        git(self.root, "push", "-q", "origin", f"HEAD~1:refs/heads/{branch}")
        self.assertEqual(self.watch("--apply"), 0)
        self.assertEqual(self.status()["baseline"]["state"], "merged")
        self.assertEqual(self.origin_branches(), ["main"])

    def test_a_record_of_another_form_fails_the_lowering_and_not_the_pass(self):
        words = baseline(3, 40)
        words["duplication"]["engine"]["clones"] = "3"
        short = baseline(3, 40)
        del short["central_objects"]["core_open_fields"]
        for measured in (words, short, "a string", [1], {"version": 3}):
            lowering = self.lower(quality_baseline=measured)
            self.assertEqual((lowering.state, lowering.entries), ("failed", 0), measured)
        self.assertEqual(self.gh_calls(), [])

    def test_two_landings_in_a_row_are_lowered_by_the_run_on_the_second(self):
        gate = post_merge.main

        def lands_during_the_run(argv):
            code = gate(argv)
            self.land("second landing", {"b": "2"})
            return code

        first = self.origin_head()
        with mock.patch.object(post_merge, "main", lands_during_the_run):
            self.assertEqual(self.watch("--apply"), 0)
        lowering = self.status()["baseline"]
        self.assertEqual(lowering["state"], "skipped")
        self.assertIn("main moved to", lowering["reason"])
        self.assertEqual((self.gh_calls(), self.status()["last_sha"]), ([], first))
        self.measure(2, 30)
        self.assertEqual(self.watch("--apply"), 0)
        self.assertEqual(self.status()["baseline"]["state"], "merged")
        self.assertEqual(self.origin_file(), text(baseline(2, 30)))

    def test_main_that_moves_while_the_branch_is_pushed_opens_nothing(self):
        head = self.origin_head()
        with mock.patch.object(main_watch_baseline, "moved", side_effect=[None, "main moved on"]):
            self.assertEqual(self.watch("--apply"), 0)
        self.assertEqual(self.status()["baseline"]["reason"], "main moved on")
        self.assertEqual(self.commands(), ["pr list"])
        self.assertEqual((self.origin_branches(), self.origin_head()), (["main"], head))

    def test_a_pull_request_that_cannot_merge_stays_open_and_main_stays_green(self):
        with mock.patch.dict(os.environ, {"FAKE_GH_FAIL_MERGE": "1"}):
            self.assertEqual(self.watch("--apply"), 0)
        lowering = self.status()["baseline"]
        self.assertEqual((lowering["state"], lowering["pr"]), ("open", "https://example.test/pull/7"))
        self.assertEqual(self.status()["result"], "green")

    def test_a_github_that_does_not_answer_fails_the_lowering_and_not_the_pass(self):
        self.gh.write_text("#!/bin/bash\nexit 1\n")
        self.assertEqual(self.watch("--apply"), 0)
        self.assertEqual(self.status()["baseline"]["state"], "failed")
        self.assertEqual(self.status()["result"], "green")

    def test_a_missing_measurement_of_the_editor_still_lowers_and_stays_open(self):
        start = self.origin_head()
        with self.scripted("needs-measurement", exit_code=main_watch.NEEDS_MEASUREMENT_EXIT,
                           extra={"quality_baseline": baseline(3, 40)}):
            self.assertEqual(self.watch("--apply"), main_watch.NEEDS_MEASUREMENT_EXIT)
        self.assertEqual(self.status()["baseline"]["state"], "merged")
        self.assertNotIn("last_sha", self.status())
        self.assertNotEqual(self.origin_head(), start)

    def test_a_red_or_flaky_run_lowers_nothing(self):
        flaked = {"quality_baseline": baseline(3, 40), "flaky_steps": [{"step": "unit"}]}
        for result, extra in (("fail", flaked), ("flaky", flaked), ("needs-measurement", flaked),
                              ("fail", {"quality_baseline": baseline(3, 40)})):
            record = {"sha": self.origin_head(), "result": result, **extra}
            self.assertIsNone(main_watch_baseline.lower(self.root, record, True, [str(self.gh)],
                                                        self.scratch))
        self.assertEqual(self.gh_calls(), [])

    def test_a_red_run_records_no_measurement(self):
        head = self.land("breaks the unit step", {"broken": "x"})
        self.assertEqual(self.watch(), main_watch.RED_EXIT)
        self.assertNotIn("quality_baseline", json.loads((self.health / f"{head}.json").read_text()))

    def test_a_number_is_never_raised_and_equal_numbers_open_nothing(self):
        above = self.lower(quality_baseline=baseline(6, 40))
        self.assertEqual((above.state, above.entries), ("skipped", 1))
        self.assertIn("raises nothing", above.reason)
        self.assertIsNone(self.lower(quality_baseline=baseline(5, 50)))
        other = baseline(3, 40)
        other["version"] += 1
        self.assertIsNone(self.lower(quality_baseline=other))
        self.assertEqual(self.gh_calls(), [])


class RevertOfAnImprovementTests(LoweringCase):
    """The culprit removed clones and was lowered before the run that found it (ADR 0221)."""

    def setUp(self):
        super().setUp()
        self.culprit = self.land("breaks the unit step", {"broken": "x"})
        self.lowering = self.land("lower", {FILE: text(baseline(3, 40))})

    def revert(self):
        with self.scripted("fail", self.culprit):
            self.assertEqual(self.watch("--apply"), main_watch.RED_EXIT)
        return self.status()

    def test_the_revert_takes_the_lowerings_merged_after_the_culprit_with_it(self):
        self.land("lower again", {FILE: text(baseline(2, 30))})
        self.land("another change", {"c": "3"})
        status = self.revert()
        self.assertEqual(status["result"], "red-reverted")
        self.assertEqual((self.gh_dir / "changes.txt").read_text().split(), ["D", "broken", "M", FILE])
        self.assertEqual(self.origin_file(), text(baseline(5, 50)))
        self.assertIn(f"baseline lowering {self.lowering[:12]}", (self.gh_dir / "commit.txt").read_text())

    def test_a_lowering_that_does_not_revert_leaves_the_culprit_and_says_why(self):
        head = self.land("raises the same numbers", {FILE: text(baseline(9, 90))})
        status = self.revert()
        self.assertEqual(status["result"], "red-not-reverted")
        self.assertIn(self.lowering[:12], status["revert"]["reason"])
        self.assertEqual((self.gh_calls(), self.origin_head()), ([], head))

    def test_a_change_of_the_file_that_is_not_downward_is_not_a_lowering(self):
        raised = self.land("raises", {FILE: text(baseline(9, 90))})
        mixed = self.land("lowers with code", {FILE: text(baseline(1, 10)), "c": "3"})
        self.assertEqual(main_watch_baseline.lowerings_after(self.root, self.culprit), [self.lowering])
        self.assertNotIn(raised, [self.lowering, mixed])
        self.assertFalse(main_watch_baseline.is_lowering(self.root, mixed))


class MeasurementRecordTests(LoweringCase):
    def test_a_measurement_is_read_only_for_the_commit_it_was_made_on(self):
        head = git(self.root, "rev-parse", "HEAD")
        quality_core.write_measured(self.root, baseline(1, 10))
        self.assertEqual(quality_core.read_measured(self.root, head), baseline(1, 10))
        self.assertIsNone(quality_core.read_measured(self.root, self.start))
        self.assertIsNone(quality_core.read_measured(Path(self.base), head))

    def test_the_record_keeps_what_was_measured_in_a_worktree_that_is_gone(self):
        head = self.origin_head()
        self.assertEqual(post_merge.main(["--repo", str(self.root), "--sha", head,
                                          "--health-dir", str(self.health)]), 0)
        self.assertEqual(list(self.scratch.iterdir()), [], "the worktree of the run is removed")
        record = json.loads((self.health / f"{head}.json").read_text())
        self.assertEqual(record["quality_baseline"], baseline(3, 40))


if __name__ == "__main__":
    unittest.main()
