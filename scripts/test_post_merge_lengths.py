import contextlib
import io
import json
import re
import subprocess
import unittest
from unittest import mock

import gate_plan
import hardening_gate
import main_watch
import post_merge_lengths
from gate_plan import ROOT
from test_post_merge_fixtures import FAKE_GATE, SyntheticRepositoryCase, git

# The stand-in gate, which also fails when the run does not say that the commit has landed.
MERGED_GATE = FAKE_GATE.replace('--list) list=1; shift;;', '--list) list=1; shift;; --merged) merged=1; shift;;').replace(
    "status=0\n", 'status=0\n[[ "${merged:-}" == 1 ]] || status=1\n', 1)
# One from before the option, which refuses what it does not know.
OLD_GATE = FAKE_GATE.replace("*) shift;;", "--merge*) exit 71;; *) shift;;")


def function(lines: int, name: str = "all") -> str:
    return f"def {name}():\n" + "    call()\n" * (lines - 1)


class LongFunctionTests(SyntheticRepositoryCase):
    FILES = {"scripts/check_all.sh": MERGED_GATE, "a": "1", "scenes.py": function(101)}

    def run_at(self, sha: str, *extra: str, code: int = 0) -> tuple[list[dict], str]:
        """The functions that a run of `sha` lists, and what it prints."""
        with contextlib.redirect_stdout(io.StringIO()) as printed:
            self.assertEqual(self.run_main(sha, *extra), code)
        return self.record(sha)["long_functions"], printed.getvalue()

    def listed(self) -> list[tuple[str, int]]:
        return [(entry["name"], entry["lines"])
                for entry in json.loads((self.health / post_merge_lengths.LIST_FILE).read_text())["functions"]]

    def two_landings(self) -> tuple[str, str]:
        return (self.add("first landing", {"scenes.py": function(111)}),
                self.add("second landing", {"scenes.py": function(121)}))

    def test_the_landings_are_named_and_main_stays_green_wherever_the_batch_ends(self):
        self.assertEqual(self.run_at(self.shas[0])[0], [])
        first, second = self.two_landings()
        later = self.add("unrelated", {"b": "2"})
        for head in (second, later):  # the newest landing made the excess, or another one is on top of it
            with self.subTest(head=head):
                [entry], printed = self.run_at(head)
                self.assertEqual((entry["path"], entry["line"], entry["name"], entry["lines"]), ("scenes.py", 1, "all", 121))
                self.assertEqual([(landing["sha"], landing["before"], landing["after"]) for landing in entry["landings"]],
                                 [(self.shas[0], 0, 101), (first, 101, 111), (second, 111, 121)])
                self.assertEqual(self.record(head)["result"], "pass")
                self.assertIn("scenes.py:1 all has 121 lines, limit 120", printed)
                self.assertIn(f"111 -> 121 lines: {second[:12]} second landing", printed)

    def test_the_first_run_lists_what_is_long_already_without_a_green_main_to_compare_with(self):
        self.two_landings()
        self.assertEqual(len(self.run_at(self.shas[-1])[0]), 1)

    def test_the_list_holds_until_the_function_is_short_again(self):
        _, second = self.two_landings()
        self.run_at(second)
        self.run_at(self.add("unrelated", {"b": "2"}))
        self.assertEqual(self.listed(), [("all", 121)])
        self.assertIn("all has 121 lines", self.run_at(self.shas[-1])[1])  # recorded already: no run, and said
        self.run_at(self.shas[0], "--force")  # a run of an older commit does not clear it
        self.assertEqual(self.listed(), [("all", 121)])
        self.run_at(self.add("moved", {"scenes.py": None, "moved.py": function(121)}))
        self.assertEqual(self.listed(), [("all", 121)])
        self.assertEqual(self.run_at(self.add("split", {"moved.py": function(120)}))[0], [])
        self.assertEqual(self.listed(), [])

    def test_a_lost_list_is_said_and_the_next_run_writes_it_again(self):
        self.two_landings()
        self.run_at(self.shas[-1])
        path = self.health / post_merge_lengths.LIST_FILE
        for lose in (path.unlink, lambda: path.write_text("{")):
            lose()
            self.assertIn("are unknown", self.run_at(self.shas[-1])[1])
        self.run_at(self.add("unrelated", {"b": "2"}))
        self.assertEqual(self.listed(), [("all", 121)])

    def test_two_functions_of_one_name_are_two_entries(self):
        both = "class A:\n" + "    " + function(130).replace("\n", "\n    ") + "\nclass B:\n    pass\n"
        self.add("one long method", {"twice.py": both})
        head = self.add("another of that name", {"twice.py": both + "\n" + function(140)})
        entries, _ = self.run_at(head)
        self.assertEqual([(entry["name"], entry["lines"], entry["landings"][-1]["subject"]) for entry in entries],
                         [("all", 140, "another of that name"), ("all", 130, "one long method")])

    def test_a_red_run_lists_them_too_and_blames_the_commit_of_the_step(self):
        self.run_at(self.shas[0])
        self.two_landings()
        broken = self.add("breaks", {"broken": "x"})
        self.assertEqual(len(self.run_at(broken, code=1)[0]), 1)
        self.assertEqual(self.record(broken)["culprit"]["sha"], broken)

    def test_lengths_that_cannot_be_read_are_said_and_do_not_cost_the_run_its_record(self):
        with mock.patch.object(hardening_gate, "source_functions", side_effect=KeyError("bad source")), \
                contextlib.redirect_stdout(io.StringIO()) as printed, contextlib.redirect_stderr(io.StringIO()) as errors:
            self.assertEqual(self.run_main(self.shas[0]), 0)
        self.assertEqual((self.record(self.shas[0])["result"], self.record(self.shas[0])["long_functions_unknown"]),
                         ("pass", "KeyError: 'bad source'"))
        self.assertIn("could not be read (KeyError: 'bad source')", errors.getvalue())
        self.assertIn("are unknown", printed.getvalue())

    def test_a_pass_of_the_watch_prints_them_also_when_nothing_is_new(self):
        self.two_landings()
        git(self.root, "remote", "add", "origin", str(self.root))
        for state in ("needs a gate", "is idle"):
            with self.subTest(state=state), contextlib.redirect_stdout(io.StringIO()) as printed:
                self.assertEqual(main_watch.main(["--apply", "--repo", str(self.root), "--health-dir", str(self.health)]), 0)
            self.assertEqual(printed.getvalue().count("scenes.py:1 all has 121 lines"), 1)
        self.assertIn("nothing new", printed.getvalue())

    def test_the_plan_prints_them_beside_the_state_of_main(self):
        self.run_at(self.shas[0])
        self.assertIsNone(gate_plan.main_health_warning(self.health))
        self.two_landings()
        self.run_at(self.add("breaks", {"broken": "x"}), code=1)
        warning = gate_plan.main_health_warning(self.health)
        self.assertIn("main is RED", warning)
        self.assertIn("all has 121 lines", warning)


class OlderGateTests(SyntheticRepositoryCase):
    FILES = {"scripts/check_all.sh": OLD_GATE, "a": "1"}

    def test_a_gate_without_the_option_is_not_given_it(self):
        with contextlib.redirect_stdout(io.StringIO()):
            self.assertEqual(self.run_main(self.shas[0]), 0)


class ReportModeTests(unittest.TestCase):
    CHECK_ALL = ROOT / "scripts/check_all.sh"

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

    def test_only_the_option_of_a_full_run_asks_for_it(self):
        text = self.CHECK_ALL.read_text()
        self.assertEqual(re.findall(r"step \S+ \S+ (\S+) .*--report\}", text), ["hardening:function-length"])
        self.assertIn('\nmerged=""\n', text)  # not from the environment
        self.assertEqual(re.findall(r"\bmerged=(\S+)", text), ['""', "1;"])
        refused = subprocess.run(["bash", self.CHECK_ALL, "--tier", "fast", "--merged", "--list"], capture_output=True, text=True)
        self.assertEqual((refused.returncode, "after the merge" in refused.stderr), (64, True))


if __name__ == "__main__":
    unittest.main()
