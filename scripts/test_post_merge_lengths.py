import contextlib
import io
import json
import os
import unittest
from unittest import mock

import hardening_gate
import main_watch
import post_merge_lengths
from test_post_merge_fixtures import FAKE_GATE, SyntheticRepositoryCase, git

# The gate's stand-in, which also fails when the run did not ask its length step for a report.
GATE = FAKE_GATE.replace("status=0\n", 'status=0\n[[ "${SOYEHT_GATE_LENGTHS_REPORT:-}" == 1 ]] || status=1\n', 1)


def function(lines: int, name: str = "all") -> str:
    return f"def {name}():\n" + "    call()\n" * (lines - 1)


class LongFunctionTests(SyntheticRepositoryCase):
    FILES = {"scripts/check_all.sh": GATE, "a": "1", "scenes.py": function(101)}

    def run_at(self, sha: str, code: int = 0) -> tuple[list[dict], str]:
        with contextlib.redirect_stdout(io.StringIO()) as printed:
            self.assertEqual(self.run_main(sha), code)
        return self.record(sha)["long_functions"], printed.getvalue()

    def two_landings(self) -> tuple[str, str]:
        self.assertEqual(self.run_at(self.shas[0])[0], [])
        return (self.add("first landing", {"scenes.py": function(111)}),
                self.add("second landing", {"scenes.py": function(121)}))

    def test_the_two_landings_are_named_and_main_stays_green_wherever_the_batch_ends(self):
        first, second = self.two_landings()
        later = self.add("unrelated", {"b": "2"})
        for head in (second, later):  # the newest landing made the excess, or another one hides it
            with self.subTest(head=head):
                (self.health / "last_green.json").write_text(json.dumps({"sha": self.shas[0]}))
                (self.health / post_merge_lengths.LEDGER_FILE).unlink()
                [entry], printed = self.run_at(head)
                self.assertEqual((entry["path"], entry["name"], entry["lines"], entry["limit"]),
                                 ("scenes.py", "all", 121, 120))
                self.assertEqual([(c["sha"], c["before"], c["after"]) for c in entry["commits"]],
                                 [(first, 101, 111), (second, 111, 121)])
                self.assertEqual(self.record(head)["result"], "pass")
                self.assertEqual(json.loads((self.health / "last_green.json").read_text())["sha"], head)
                self.assertIn("second landing", printed)
        self.assertNotIn(post_merge_lengths.REPORT_ENV, os.environ)

    def test_the_report_returns_until_the_function_is_short_again(self):
        _, second = self.two_landings()
        self.run_at(second)
        grown = self.add("third landing", {"scenes.py": function(125)})
        [entry], _ = self.run_at(grown)
        self.assertEqual((entry["lines"], [c["after"] for c in entry["commits"]]), (125, [111, 121, 125]))
        self.assertEqual(len(self.run_at(self.add("unrelated", {"b": "2"}))[0]), 1)
        self.assertEqual(self.run_at(self.add("split", {"scenes.py": function(120)}))[0], [])

    def test_a_red_run_reports_it_too_and_blames_the_commit_of_the_step(self):
        self.two_landings()
        broken = self.add("breaks", {"broken": "x"})
        [entry], _ = self.run_at(broken, code=1)
        self.assertEqual(entry["lines"], 121)
        self.assertEqual(self.record(broken)["culprit"]["sha"], broken)

    def test_growth_within_the_limit_and_a_first_run_report_nothing(self):
        self.assertEqual(self.run_at(self.shas[0])[0], [])
        self.assertEqual(self.run_at(self.add("within", {"scenes.py": function(120)}))[0], [])

    def test_a_comparison_that_fails_does_not_cost_the_run_its_record(self):
        with mock.patch("post_merge.long_functions", side_effect=ValueError("bad ledger")), \
                contextlib.redirect_stdout(io.StringIO()) as printed:
            self.assertEqual(self.run_main(self.shas[0]), 0)
        self.assertEqual(self.record(self.shas[0])["result"], "pass")
        self.assertIn("could not be compared: ValueError: bad ledger", printed.getvalue())

    def test_the_watch_prints_and_keeps_the_report(self):
        self.two_landings()
        git(self.root, "update-ref", "refs/remotes/origin/main", "HEAD")
        git(self.root, "remote", "add", "origin", str(self.root))
        with contextlib.redirect_stdout(io.StringIO()) as printed:
            code = main_watch.main(["--repo", str(self.root), "--health-dir", str(self.health)])
        self.assertEqual(code, 0)
        self.assertIn("scenes.py all has 121 lines", printed.getvalue())
        self.assertEqual(len(json.loads((self.health / "watch.json").read_text())["long_functions"]), 1)


class ReportModeTests(unittest.TestCase):
    def run_check(self, check: str, *arguments: str) -> int:
        with mock.patch("sys.argv", ["hardening_gate.py", check, *arguments]), \
                mock.patch.object(hardening_gate, "resolve_base", return_value="base"), \
                mock.patch.object(hardening_gate, "metrics"), mock.patch.object(hardening_gate, "WorkingTree"), \
                mock.patch.object(hardening_gate, "CommitTree"), \
                mock.patch.object(hardening_gate, "check_lengths", return_value=True), \
                mock.patch.object(hardening_gate, "check_sql", return_value=True), \
                contextlib.redirect_stdout(io.StringIO()):
            return hardening_gate.main()

    def test_only_the_length_check_reports_and_only_when_asked(self):
        self.assertEqual(self.run_check("check-function-length"), 1)
        self.assertEqual(self.run_check("check-function-length", "--report"), 0)
        self.assertEqual(self.run_check("check-no-sql-outside-store", "--report"), 1)


if __name__ == "__main__":
    unittest.main()
