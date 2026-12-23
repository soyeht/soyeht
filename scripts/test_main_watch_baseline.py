"""The quality baseline is lowered after the merge (ADR 0221): the run records what its check
measured, and the watch sets the file to it through a pull request of its own. The gate and `gh`
are the stand-ins of `test_main_watch.py`; no scanner runs here."""

import copy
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
    'case "$1 $2" in\n    "pr list") cat "$FAKE_GH_DIR/open.json" 2>/dev/null || echo "[]" ;;\n',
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

    def open_pull_requests(self, *branches):
        listed = [{"headRefName": branch, "url": "https://example.test/pull/5"} for branch in branches]
        (self.gh_dir / "open.json").write_text(json.dumps(listed))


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

    def test_a_second_pull_request_is_not_opened_while_one_is_open(self):
        head = self.origin_head()
        self.open_pull_requests("someone/else", main_watch_baseline.BRANCH_PREFIX + "0123456789ab")
        self.assertEqual(self.watch("--apply"), 0)
        lowering = self.status()["baseline"]
        self.assertEqual(lowering["state"], "skipped")
        self.assertIn("https://example.test/pull/5", lowering["reason"])
        self.assertEqual((self.commands(), self.origin_head()), (["pr list"], head))
        self.assertEqual(self.status()["last_sha"], head)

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
        record = {"sha": self.origin_head(), "result": "pass"}
        lower = lambda measured: main_watch_baseline.lower(
            self.root, {**record, "quality_baseline": measured}, True, [str(self.gh)], self.scratch)
        above = lower(baseline(6, 40))
        self.assertEqual((above.state, above.entries), ("skipped", 1))
        self.assertIn("raises nothing", above.reason)
        self.assertIsNone(lower(baseline(5, 50)))
        other = copy.deepcopy(baseline(3, 40))
        other["version"] += 1
        self.assertIsNone(lower(other))
        self.assertEqual(self.gh_calls(), [])


class MeasurementRecordTests(LoweringCase):
    def test_a_measurement_is_read_only_for_the_commit_it_was_made_on(self):
        head = git(self.root, "rev-parse", "HEAD")
        quality_core.write_measured(self.root, baseline(1, 10))
        self.assertEqual(quality_core.read_measured(self.root, head), baseline(1, 10))
        self.assertIsNone(quality_core.read_measured(self.root, self.start))
        self.assertIsNone(quality_core.read_measured(Path(self.base), head))


if __name__ == "__main__":
    unittest.main()
