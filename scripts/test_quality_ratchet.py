"""What the baseline as a maximum still refuses (ADR 0221): a check that no longer sees what it
counts, a reason written for an earlier raise, and a landing gated against another baseline."""

import copy
import json
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

from check_quality import blind_entries
from quality_core import BASELINE_NAME, JUSTIFICATIONS_NAME, new_justifications, tool_paths
from review_report import render
from test_check_quality import (CENTRAL_ZEROES, ROOT, GateFixture, empty_measurement, git,
                                publish_as_origin_main)

SHARED = "apps/shared/Sources"


def one_area(area: str, central: dict) -> dict:
    baseline = empty_measurement()
    baseline["duplication"] = {area: {"clones": 0, "duplicated_lines": 0}}
    baseline["central_objects"] = central
    return baseline


class BlindEntryTests(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.root = Path(directory.name)

    def make(self, *paths):
        for path in paths:
            (self.root / path).mkdir(parents=True, exist_ok=True)

    def test_every_path_of_a_scan_must_exist_even_for_an_area_at_zero(self):
        baseline = one_area("swift_all", {})
        self.make(SHARED, "apps/dictation", "apps/mac/Sources")
        (problem,) = blind_entries(self.root, baseline, baseline)
        self.assertIn("duplication swift_all: apps/ios/Sources is not there", problem)
        self.make("apps/ios/Sources")
        self.assertEqual(blind_entries(self.root, baseline, baseline), [])

    def test_a_central_object_needs_its_path_and_its_struct(self):
        baseline = one_area("shared", {"core_open_fields": 0, "engine_client_extension_files": 0})
        self.make("apps/shared")
        problems = "\n".join(blind_entries(self.root, baseline, baseline))
        self.assertIn(f"engine_client_extension_files: {SHARED} is not there", problems)
        self.assertIn("no `pub struct Core`", problems)

    def test_a_count_reaches_zero_only_when_the_change_writes_it(self):
        self.make("apps/shared", SHARED, "apps/desktop/crates/soyeht-desktop/src")
        baseline = one_area("shared", {"workbench_impl_files": 7})
        renamed = one_area("shared", {"workbench_impl_files": 0})
        (problem,) = blind_entries(self.root, baseline, renamed)
        self.assertIn("workbench_impl_files: baseline 7, actual 0", problem)
        self.assertEqual(blind_entries(self.root, renamed, renamed), [])

    def test_the_review_report_shows_them_as_failures(self):
        before = empty_measurement()
        before["central_objects"] = dict(CENTRAL_ZEROES)
        report = render(before, before, before, "main", "SKIPPED", before, blind=["gone: x"])
        self.assertIn("regress past the checked-in baseline:\n  gone: x", report)


class ReasonTests(unittest.TestCase):
    def test_a_reason_main_already_holds_justifies_no_further_raise(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            path = root / JUSTIFICATIONS_NAME
            path.parent.mkdir()
            old = {"duplication.engine.clones": {"value": 265, "reason": "an earlier raise"}}
            path.write_text(json.dumps(old))
            publish_as_origin_main(root)
            self.assertEqual(new_justifications(root, "HEAD"), {})
            rewritten = copy.deepcopy(old)
            rewritten["duplication.engine.clones"]["reason"] = "this raise"
            path.write_text(json.dumps(rewritten))
            self.assertEqual(new_justifications(root, "HEAD"), rewritten)


class LandingTests(unittest.TestCase):
    def test_a_landing_gated_before_a_lowering_is_checked_again_on_the_new_main(self):
        jscpd, machete = tool_paths(ROOT)
        with tempfile.TemporaryDirectory() as directory:
            base = Path(directory)
            fixture = GateFixture(base / "repo", jscpd, machete)
            origin = base / "origin.git"
            subprocess.run(["git", "init", "--quiet", "--bare", str(origin)], check=True)
            git(fixture.root, "remote", "add", "origin", str(origin))
            git(fixture.root, "push", "--quiet", "origin", "HEAD:refs/heads/main")
            gated = self.head(fixture.root)
            # The file the gate saw: nothing is measured, so no scanner is needed.
            same = self.landing(fixture.root, gated)
            self.assertEqual(same.returncode, 0, same.stderr)
            self.assertIn("has the baseline the gate saw", same.stdout)
            # The watch lowers the padding literal that this tree (the landing change) still holds.
            path = fixture.root / BASELINE_NAME
            lowered = json.loads(path.read_text())
            lowered["loose_literals"] = {}
            path.write_text(json.dumps(lowered))
            publish_as_origin_main(fixture.root)
            git(fixture.root, "push", "--quiet", "origin", "HEAD:refs/heads/main")
            moved = self.head(fixture.root)
            git(fixture.root, "checkout", "--quiet", gated)
            unmerged = self.landing(fixture.root, gated)
            self.assertEqual(unmerged.returncode, 1)
            self.assertIn("merge origin/main into this tree", unmerged.stderr)
            git(fixture.root, "checkout", "--quiet", moved)
            checked = self.landing(fixture.root, gated)
            self.assertEqual(checked.returncode, 1)
            self.assertIn("REGRESSION: literal apps/mac/Sources/Item.swift", checked.stderr)

    def head(self, root):
        return subprocess.run(["git", "rev-parse", "HEAD"], cwd=root, check=True,
                              capture_output=True, text=True).stdout.strip()

    def landing(self, root, gated):
        return subprocess.run(
            [sys.executable, str(ROOT / "scripts/check_quality.py"), "--root", str(root),
             "--if-baseline-moved", gated],
            capture_output=True, text=True, timeout=600,
        )


if __name__ == "__main__":
    unittest.main()
