"""The hosted check's verdict: the text of now, and a gate that covered what the pull request changes now."""

from __future__ import annotations

import contextlib
import io
import os
import re
import subprocess
import tempfile
import unittest
from pathlib import Path
from unittest import mock

import gate_plan
import hardening_gate
import hosted_gate
import post_merge_gate
import post_merge_hosts
import test_gate_list as gate_list
from hosted_gate import FAILURE, SUCCESS, WAITING

WORKFLOW = (hosted_gate.ROOT / ".github/workflows/check-all.yml").read_text()
ACTION = (hosted_gate.ROOT / ".github/actions/pr-text/action.yml").read_text()
OLD, NEW = "a" * 40, "b" * 40


def check(number: int, conclusion: str | None, *, base: str = OLD, name: str | None = None, app: str = "github-actions"):
    return {"id": number, "name": name or f"merge-gate (base {base})", "app": {"slug": app},
            "status": "completed" if conclusion else "in_progress", "conclusion": conclusion}


class NewestGateTests(unittest.TestCase):
    def test_the_newest_gate_decides_and_a_skipped_one_says_nothing(self):
        for checks, expected in (
            ([check(1, "success")], (SUCCESS, OLD)),
            ([check(3, "skipped"), check(2, "success", base=NEW), check(1, "failure")], (SUCCESS, NEW)),
            ([check(1, "success"), check(2, "failure")], (FAILURE, OLD)),
            ([check(1, "success"), check(2, "cancelled")], (FAILURE, OLD)),
            ([check(1, "success"), check(2, None)], (WAITING, OLD)),
        ):
            with self.subTest(checks=checks):
                self.assertEqual(hosted_gate.newest_gate(checks), expected)

    def test_a_head_with_no_gate_of_this_workflow_waits(self):
        for checks in ([], [check(1, "skipped")], [check(1, "success", app="someone-else")],
                       [check(1, "success", name="check-all")], [check(1, "success", name="merge-gate")]):
            with self.subTest(checks=checks):
                self.assertEqual(hosted_gate.newest_gate(checks), (WAITING, None))


class LiveEventTests(unittest.TestCase):
    EVENT = {"action": "opened", "pull_request": {"number": 7, "head": {"sha": NEW}, "title": "old", "body": "old",
                                                  "base": {"sha": OLD, "ref": "below"}}}

    def test_the_text_and_the_base_are_those_of_now(self):
        now = {"head": {"sha": NEW}, "title": "new", "body": None, "base": {"sha": NEW, "ref": "main"}}
        live = hosted_gate.live_event(self.EVENT, now)
        self.assertEqual(live["pull_request"], {"number": 7, **now})
        self.assertEqual(self.EVENT["pull_request"]["title"], "old")

    def test_a_newer_head_is_another_runs_business(self):
        with self.assertRaises(hosted_gate.HostedGateError):
            hosted_gate.live_event(self.EVENT, {"head": {"sha": OLD}, "title": "", "body": "", "base": {}})


class GateStateTests(unittest.TestCase):
    """In a repository with main, a branch `below` and the pull request's branch on top of it."""

    def setUp(self):
        self.root = Path(self.enterContext(tempfile.TemporaryDirectory()))
        self.git("init", "-q", "-b", "main")
        self.commit("main.txt")
        self.git("checkout", "-q", "-b", "below")
        self.below = self.commit("below.txt")
        self.git("checkout", "-q", "-b", "top")
        self.head = self.commit("top.txt")

    def git(self, *arguments: str) -> str:
        identity = ("-c", "user.name=t", "-c", "user.email=t@example.com", "-c", "commit.gpgsign=false")
        return hosted_gate.git(self.root, *identity, *arguments)

    def commit(self, name: str) -> str:
        (self.root / name).write_text(name + "\n")
        self.git("add", ".")
        self.git("commit", "-q", "-m", name)
        return self.git("rev-parse", "HEAD")

    def merge_onto(self, branch: str) -> None:
        """What a runner checks out: the merge of the head into the base branch."""
        self.git("checkout", "-q", "--detach", branch)
        self.git("merge", "-q", "--no-ff", "-m", "merge", self.head)

    def state(self, result: str | None = None, checks: list[dict] = ()) -> tuple[str, str]:
        event = {"pull_request": {"head": {"sha": self.head}, "base": {"sha": self.below}}}
        errors = io.StringIO()
        with mock.patch.object(hosted_gate, "api", return_value=[{"check_runs": list(checks)}]), \
                contextlib.redirect_stderr(errors):
            return hosted_gate.gate_state(event, result, "o/r", self.root), errors.getvalue()

    def test_the_result_of_this_run_or_of_the_newest_check(self):
        self.merge_onto("below")
        for result, state in (("success", SUCCESS), ("failure", FAILURE), ("cancelled", FAILURE), ("skipped", FAILURE)):
            with self.subTest(result=result):
                self.assertEqual(self.state(result)[0], state)
        self.assertEqual(self.state(checks=[check(1, "success", base=self.below)])[0], SUCCESS)
        self.assertEqual(self.state(checks=[check(1, None, base=self.below)])[0], WAITING)

    def test_a_retarget_after_the_branch_below_landed_keeps_the_gate(self):
        self.git("checkout", "-q", "main")
        self.git("merge", "-q", "--squash", "below")
        self.git("commit", "-q", "-m", "land below")
        self.commit("other.txt")
        self.merge_onto("main")
        self.assertEqual(self.state(checks=[check(1, "success", base=self.below)]), (SUCCESS, ""))

    def test_a_retarget_that_adds_files_the_gate_did_not_see_is_red(self):
        self.merge_onto("main")
        for arguments in ({"checks": [check(1, "success", base=self.below)]}, {"result": "success"}):
            state, errors = self.state(**arguments)
            self.assertEqual(state, FAILURE)
            self.assertIn("below.txt", errors)
            self.assertIn("close and reopen", errors)

    def test_a_checkout_of_another_head_establishes_nothing(self):
        self.merge_onto("below")
        self.head = self.below
        with self.assertRaises(hosted_gate.HostedGateError):
            self.state("success")

    def test_a_push_has_no_text(self):
        self.assertEqual(hosted_gate.gate_state({}, "success", "o/r"), SUCCESS)
        self.assertEqual(hosted_gate.gate_state({}, "failure", "o/r"), FAILURE)


class PullRequestTextTests(unittest.TestCase):
    """`--pr-text only` and `--pr-text skip` divide a run by whether a step reads the pull request's text."""

    STEPS = {"forbidden-terms:scan", "hardening:verification-not-weakened", "hardening:test-growth"}

    def test_the_two_halves_are_the_whole_tier_for_every_kind_of_change(self):
        for tier in ("fast", "full"):
            for files in (gate_list.DOCS_ONLY, gate_list.DESKTOP_ONLY, gate_list.ENGINE_CORE, gate_list.SCRIPTS_ONLY):
                with self.subTest(tier=tier, files=files):
                    whole = gate_list.listed_steps(tier, files)
                    text = gate_list.listed_steps(tier, files, "--pr-text", "only")
                    rest = gate_list.listed_steps(tier, files, "--pr-text", "skip")
                    self.assertEqual(set(text), self.STEPS)
                    self.assertEqual(rest, [step_id for step_id in whole if step_id not in self.STEPS])
                    self.assertEqual(sorted(text + rest), sorted(whole))

    def test_only_those_steps_receive_the_event_file(self):
        # `"$@"` is the scanner arguments, `--event-file` among them: a step without it cannot read the text.
        commands = {step_id: command for _, _, step_id, command in
                    hardening_gate.gate_steps((hosted_gate.ROOT / "scripts/check_all.sh").read_text())}
        self.assertEqual({step_id for step_id, command in commands.items() if '"$@"' in command}, self.STEPS)
        self.assertFalse([step_id for step_id, command in commands.items() if "event" in command and "-file" in command])

    def test_bad_combinations_are_usage_errors(self):
        for arguments in (["--pr-text", "some"], ["--pr-text", "only", "--only", "layers:check"]):
            with self.subTest(arguments=arguments):
                result = subprocess.run(["bash", "scripts/check_all.sh", "--list", *arguments],
                                        cwd=hosted_gate.ROOT, capture_output=True, text=True)
                self.assertEqual(result.returncode, 64)


class PartsTests(unittest.TestCase):
    """The hosted gate runs its steps in parts, on two systems: together they are the gate, no less."""

    def parts_for(self, tier: str, files: list[str]) -> tuple[dict[str, list[str]], list[str]]:
        """The steps of each part, and the steps of the whole run, for a change of `files`."""
        rest = gate_list.listed_steps(tier, files, "--pr-text", "skip")
        areas = {step_id: area for area, _, step_id in gate_list.gate_steps()}
        rows = hosted_gate.divide({step_id: areas[step_id] for step_id in rest})
        for row in rows:
            self.assertEqual(row["runner"].startswith("macos"), row["part"] == hosted_gate.MAC_PART)
        return {row["part"]: row["steps"].split(",") for row in rows}, rest

    def test_the_parts_and_the_text_steps_are_the_whole_tier_for_every_kind_of_change(self):
        for tier in ("fast", "full"):
            for files in (gate_list.DOCS_ONLY, gate_list.DESKTOP_ONLY, gate_list.ENGINE_CORE, gate_list.SCRIPTS_ONLY,
                          gate_list.ANDROID_APP, ["contracts/protocol.json"], ["apps/mac/Sources/A.swift"]):
                with self.subTest(tier=tier, files=files):
                    parts, rest = self.parts_for(tier, files)
                    self.assertEqual(sorted(step_id for steps in parts.values() for step_id in steps), sorted(rest))
                    text = gate_list.listed_steps(tier, files, "--pr-text", "only")
                    self.assertEqual(sorted(rest + text), sorted(gate_list.listed_steps(tier, files)))

    def test_only_a_change_that_needs_a_mac_takes_one(self):
        for files, parts in (
            (gate_list.DOCS_ONLY, {"checks"}),
            (gate_list.DESKTOP_ONLY, {"checks", "desktop"}),
            (["apps/mac/Sources/A.swift"], {"checks", "mac"}),
            (gate_list.ENGINE_CORE, {"checks", "engine", "mac"}),
        ):
            with self.subTest(files=files):
                self.assertEqual(set(self.parts_for("fast", files)[0]), parts)
        self.assertEqual(
            {step_id.split(":")[0] for step_id in self.parts_for("fast", ["contracts/protocol.json"])[0]["mac"]}, {"swift"})

    def test_a_step_and_what_it_needs_are_in_one_part(self):
        parts, _ = self.parts_for("full", gate_list.ENGINE_CORE)
        part_of = {step_id: part for part, steps in parts.items() for step_id in steps}
        for step_id, needed in post_merge_gate.PREREQUISITES.items():
            for prerequisite in needed if step_id in part_of else ():
                with self.subTest(step=step_id, prerequisite=prerequisite):
                    self.assertEqual(part_of[prerequisite], part_of[step_id])

    def test_what_the_local_gate_sends_to_a_linux_host_runs_on_linux_here_too(self):
        linux = [area for areas in hosted_gate.LINUX_PARTS.values() for area in areas]
        self.assertEqual(len(linux), len(set(linux)))
        self.assertLessEqual(set(linux), set(gate_plan.ALL_AREAS))
        self.assertLessEqual(set(post_merge_hosts.REMOTE_AREAS), set(linux))

    def test_a_plan_that_cannot_be_listed_or_is_empty_is_an_error(self):
        for areas in (None, {}):
            with mock.patch.object(hosted_gate, "gate_step_areas", return_value=areas), \
                    self.assertRaises(hosted_gate.HostedGateError):
                hosted_gate.plan(OLD, everything=False)

    def test_a_plan_of_everything_has_every_part_and_the_whole_workspace(self):
        parts, engine_tests = hosted_gate.plan(None, everything=True)
        self.assertEqual({row["part"] for row in parts}, {*hosted_gate.LINUX_PARTS, hosted_gate.MAC_PART})
        self.assertEqual(engine_tests, "")
        self.assertNotIn("SOYEHT_GATE_FILES_FROM", os.environ)


class WorkflowTests(unittest.TestCase):
    """What the workflow must keep saying for the script above to be right."""

    def verdict(self, **environment: str) -> int:
        script = re.search(r"- name: Verdict\n.*?run: \|\n(.*)", WORKFLOW, re.DOTALL)[1]
        return self.shell(script, **environment)

    def shell(self, script: str, **environment: str) -> int:
        return subprocess.run(["bash", "-e", "-c", script], env={"PATH": "/usr/bin:/bin", **environment},
                              capture_output=True).returncode

    def test_the_verdict_passes_only_when_both_passed(self):
        for edited, gate, text, passes in (
            ("false", "success", "success", True), ("true", "success", "success", True),
            ("false", "success", "failure", False), ("false", "failure", "success", False),
            ("false", "", "success", False), ("false", "success", "skipped", False),
            # A gate still running: the job has another name than `check-all`, and only after an edit.
            ("true", "waiting", "success", True), ("true", "waiting", "failure", False),
            ("false", "waiting", "success", False), ("true", "", "success", False), ("", "", "", False),
        ):
            with self.subTest(edited=edited, gate=gate, text=text):
                self.assertEqual(self.verdict(EDITED=edited, GATE=gate, TEXT=text) == 0, passes)

    def test_a_waiting_verdict_is_not_called_check_all(self):
        self.assertIn("name: check-all${{ needs.pr-text.outputs.gate == 'waiting' && ' (waiting for merge-gate)' || '' }}",
                      WORKFLOW)

    def test_an_edit_starts_no_gate_and_cancels_none(self):
        self.assertIn("group: check-all-${{ github.ref }}${{ github.event.action == 'edited' && '-text' || '' }}", WORKFLOW)
        gate = WORKFLOW.split("\n  plan:\n")[1].split("\n  pr-text:\n")[0]
        self.assertIn("  if: github.event.action != 'edited'\n", gate.split("\n  part:\n")[0])
        self.assertIn("    if: always() && github.event.action != 'edited'\n", gate.split("\n  merge-gate:\n")[1])
        self.assertEqual(gate.count('--pr-text skip --only "$STEPS"'), gate.count("bash scripts/check_all.sh"))
        self.assertNotIn("FORBIDDEN_TERMS", gate)

    def test_the_gate_is_green_only_when_the_plan_and_every_part_are(self):
        script = re.search(r"- name: Every part passed\n.*?run: \|\n(.*?)\n  #", WORKFLOW, re.DOTALL)[1]
        self.assertIn("needs: [plan, part]", WORKFLOW)
        for plan in ("success", "failure", "cancelled", "skipped", ""):
            for parts in ("success", "failure", "cancelled", "skipped", ""):
                with self.subTest(plan=plan, parts=parts):
                    code = self.shell(script, PLAN=plan, PARTS=parts)
                    self.assertEqual(code == 0, plan == parts == "success")

    def test_the_name_of_the_gate_job_carries_its_base(self):
        name = re.search(r"name: merge-gate\$\{\{ github\.event\.pull_request && format\('(.*?)', (\S+)\)", WORKFLOW)
        self.assertEqual(name[2], "github.event.pull_request.base.sha")
        self.assertTrue(hosted_gate.GATE_CHECK.fullmatch("merge-gate" + name[1].format(OLD)))

    def test_the_workflow_has_no_more_rights_than_reading(self):
        self.assertEqual(re.findall(r"permissions:\n((?:  .*\n)+)", WORKFLOW), ["  contents: read\n"])
        self.assertNotIn("pull_request_target", WORKFLOW)
        for text in (WORKFLOW, ACTION):
            for action in re.findall(r"uses: (\S+)", text):
                self.assertRegex(action, r"^(\./\.github/actions/\S+|actions/[\w-]+@[0-9a-f]{40})$")


if __name__ == "__main__":
    unittest.main()
