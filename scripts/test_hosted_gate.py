"""The hosted check's verdict: the text of now, and a gate that covered what the pull request changes now."""

from __future__ import annotations

import contextlib
import io
import json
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
from test_gate_workflows import evaluate

WORKFLOW = (hosted_gate.ROOT / ".github/workflows/check-all.yml").read_text()
ACTION = (hosted_gate.ROOT / ".github/actions/pr-text/action.yml").read_text()
OLD, NEW = "a" * 40, "b" * 40


def check(number: int, conclusion: str | None, *, base: str = OLD, name: str | None = None, app: str = "github-actions",
          started: int | None = None):
    return {"id": number, "started_at": f"2026-12-22T05:{started or number:02}:00Z", "name": name or f"merge-gate (base {base})", "app": {"slug": app},
            "status": "completed" if conclusion else "in_progress", "conclusion": conclusion}


class NewestGateTests(unittest.TestCase):
    def test_the_newest_gate_decides_and_a_skipped_one_says_nothing(self):
        for checks, expected in (
            ([check(1, "success")], (SUCCESS, OLD)),
            ([check(3, "skipped"), check(2, "success", base=NEW), check(1, "failure")], (SUCCESS, NEW)),
            ([check(1, "success"), check(2, "failure")], (FAILURE, OLD)),
            ([check(1, "success"), check(2, "cancelled")], (FAILURE, OLD)),
            ([check(1, "success"), check(2, None)], (WAITING, OLD)),
            # The run of the first gate had another job run again: its green check was copied.
            ([check(3, "success", started=1), check(2, "failure")], (FAILURE, OLD)),
            ([check(1, "success"), {**check(2, None), "started_at": None}], (WAITING, OLD)),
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

    def state(self, result: str | None = None, checks: list[dict] = (), compared: str | None = None,
              event_base: str | None = None, branch: str = "main") -> tuple[str, str]:
        event = {"pull_request": {"head": {"sha": self.head}, "base": {"sha": event_base or self.below, "ref": branch}}}
        errors = io.StringIO()
        with mock.patch.object(hosted_gate, "api", return_value=[{"check_runs": list(checks)}]), \
                contextlib.redirect_stderr(errors):
            return (hosted_gate.gate_state(event, result, "o/r", self.root, compared or self.below),
                    errors.getvalue())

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

    def test_the_base_of_a_result_is_the_one_its_gate_compared_with_and_not_the_events(self):
        old = self.git("rev-parse", "main")
        self.merge_onto("main")
        # The gate compared with the branch below, so it did not see `below.txt`; the event names main.
        state, errors = self.state("success", compared=self.below, event_base=old)
        self.assertEqual((state, "below.txt" in errors), (FAILURE, True))
        self.assertEqual(self.state("success", compared=old, event_base=self.below), (SUCCESS, ""))
        event = {"pull_request": {"head": {"sha": self.head}, "base": {"sha": old}}}
        with mock.patch.object(hosted_gate, "api", return_value=[{"check_runs": []}]):
            for missing in (None, ""):
                with self.assertRaisesRegex(hosted_gate.HostedGateError, "--base"):
                    hosted_gate.gate_state(event, "success", "o/r", self.root, missing)

    def test_a_later_gate_of_the_same_head_that_failed_overrules_the_result_of_this_run(self):
        self.merge_onto("below")
        for later, state in (("failure", FAILURE), ("success", SUCCESS), (None, SUCCESS)):
            checks = [check(1, "success", base=self.below), check(2, later, base=self.below)]
            self.assertEqual(self.state("success", checks)[0], state)

    def test_a_head_that_never_had_a_gate_says_how_to_get_one(self):
        self.merge_onto("below")
        state, errors = self.state(checks=[check(1, "success", name="check-all")])
        self.assertEqual(state, WAITING)
        self.assertIn("close and reopen", errors)
        self.assertEqual(self.state(checks=[check(1, None)]), (WAITING, ""))
        state, errors = self.state(branch="below")
        self.assertEqual(state, WAITING)
        self.assertIn("is below. The gate starts when it is main", errors)

    def test_a_base_that_cannot_be_fetched_is_an_error_that_says_what_to_do(self):
        self.merge_onto("below")
        with self.assertRaisesRegex(hosted_gate.HostedGateError, "close and reopen"):
            self.state(checks=[check(1, "success", base=OLD)])

    def merged_base(self, ref: str, sha: str) -> str:
        """For a pull request whose base is `sha` of the branch `ref` now."""
        for branch in ("main", "below"):
            self.git("update-ref", f"refs/remotes/origin/{branch}", branch)
        request = {"head": {"sha": self.head}, "base": {"ref": ref, "sha": sha}}
        return hosted_gate.merged_base({"pull_request": request}, self.root)

    def test_the_steps_compare_with_the_base_branch_as_the_merge_has_it(self):
        old = self.git("rev-parse", "main")
        self.git("checkout", "-q", "main")
        landed = self.commit("landed-since.txt")
        self.merge_onto("main")
        self.assertEqual(self.merged_base("main", old), landed)

    def test_the_gate_compares_with_what_the_merge_goes_into_and_not_with_an_older_base(self):
        self.git("checkout", "-q", "main")
        landed = self.commit("landed-since.txt")
        for branch, parent in (("main", landed), ("below", self.below)):
            self.merge_onto(branch)
            with self.subTest(branch=branch):
                self.assertEqual(hosted_gate.merges_into(self.root), parent)
        self.git("checkout", "-q", "main")
        with self.assertRaisesRegex(hosted_gate.HostedGateError, "not the merge commit"):
            hosted_gate.merges_into(self.root)

    def test_a_merge_of_another_head_or_with_the_base_before_a_retarget_is_refused(self):
        main = self.git("rev-parse", "main")
        for merged_onto, ref, sha in (("below", "main", main), ("main", "below", self.below)):
            self.merge_onto(merged_onto)
            with self.subTest(ref=ref), self.assertRaisesRegex(hosted_gate.HostedGateError, "not the merge with"):
                self.merged_base(ref, sha)
        self.merge_onto("below")
        merge = self.git("rev-parse", "HEAD")
        self.git("checkout", "-q", "below")
        self.git("commit", "-q", "--amend", "-m", "rewritten")
        self.git("checkout", "-q", merge)
        with self.assertRaisesRegex(hosted_gate.HostedGateError, "was rewritten.*push, or close and reopen"):
            self.merged_base("below", self.git("rev-parse", "below"))
        self.merge_onto("main")
        self.head = self.below
        with self.assertRaisesRegex(hosted_gate.HostedGateError, "newer head"):
            self.merged_base("main", main)

    def test_a_push_has_no_text(self):
        self.assertEqual(hosted_gate.gate_state({}, "success", "o/r"), SUCCESS)
        self.assertEqual(hosted_gate.gate_state({}, "failure", "o/r"), FAILURE)


class CommandTests(unittest.TestCase):
    """The commands as the action calls them, with the API answered by a `gh` of the test."""

    NOW = {"number": 7, "head": {"sha": NEW}, "title": "t", "body": "b", "base": {"sha": OLD, "ref": "main"}}

    def setUp(self):
        self.scratch = Path(self.enterContext(tempfile.TemporaryDirectory()))
        event = self.scratch / "event.json"
        event.write_text(json.dumps({"pull_request": {**self.NOW, "body": "of the event"}}))
        environment = {"GITHUB_EVENT_PATH": str(event), "GITHUB_REPOSITORY": "o/r"}
        self.enterContext(mock.patch.dict(hosted_gate.os.environ, environment))
        self.enterContext(mock.patch.object(hosted_gate, "merged_base", return_value=OLD))

    def run_command(self, *arguments: str, now: dict) -> tuple[int, str, str]:
        output, errors = io.StringIO(), io.StringIO()
        with mock.patch.object(hosted_gate, "api", return_value=[now]) as api, \
                contextlib.redirect_stdout(output), contextlib.redirect_stderr(errors):
            code = hosted_gate.main(list(arguments))
        api.assert_called_once_with("repos/o/r/pulls/7")
        return code, output.getvalue(), errors.getvalue()

    def test_an_edit_while_the_text_is_judged_fails_the_job(self):
        out = self.scratch / "live.json"
        code, output, _ = self.run_command("event", "--out", str(out), now=self.NOW)
        values = dict(line.split("=", 1) for line in output.splitlines())
        self.assertEqual((code, values["base"]), (0, OLD))
        self.assertEqual(json.loads(out.read_text())["pull_request"], self.NOW)
        for change, expected in (
            ({}, 0), ({"title": "u"}, 1), ({"body": "c"}, 1), ({"body": None}, 1),
            ({"base": {"sha": OLD, "ref": "below"}}, 1), ({"base": {"sha": NEW, "ref": "main"}}, 0),
            ({"head": {"sha": OLD}}, 1),
        ):
            with self.subTest(change=change):
                code, output, errors = self.run_command("unchanged", "--digest", values["digest"], now={**self.NOW, **change})
                self.assertEqual((code, output), (expected, ""))
                self.assertEqual(bool(errors), bool(expected))

    def test_the_api_is_asked_again_and_then_given_up(self):
        failed = subprocess.CompletedProcess([], 1, "", "HTTP 502")
        page = subprocess.CompletedProcess([], 0, '[{"a": 1}]', "")
        with mock.patch.object(hosted_gate.time, "sleep"), mock.patch.object(hosted_gate.subprocess, "run") as run:
            run.side_effect = [failed, page]
            self.assertEqual(hosted_gate.api("x"), [{"a": 1}])
            run.side_effect = [failed] * hosted_gate.API_ATTEMPTS
            with self.assertRaisesRegex(hosted_gate.HostedGateError, "HTTP 502"):
                hosted_gate.api("x")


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
        for arguments in (["--pr-text", "some"], ["--pr-text=some"], ["--pr-text", "only", "--only", "layers:check"]):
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
            self.assertEqual(row["runner"].startswith("macos"), row["part"] not in hosted_gate.LINUX_PARTS)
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
            (["apps/mac/Sources/A.swift"], {"checks", "mac-apps"}),
            (gate_list.ENGINE_CORE, {"checks", "engine", "mac"}),
        ):
            with self.subTest(files=files):
                self.assertEqual(set(self.parts_for("fast", files)[0]), parts)
        self.assertEqual(
            {step_id.split(":")[0] for step_id in self.parts_for("fast", ["contracts/protocol.json"])[0]["mac"]}, {"swift"})

    def planned(self, files: list[str], mac_only: bool = False) -> dict[str, list[str]]:
        """The steps of each part, as the `plan` command divides a change of `files`; `self.log` has what it says."""
        areas = {step_id: area for area, _, step_id in gate_list.gate_steps()}
        packages = gate_plan.read_workspaces(hosted_gate.ROOT)

        def listed(_root, _command, tier, _only, _base):
            return {step_id: areas[step_id] for step_id in gate_list.listed_steps(tier, files, "--pr-text", "skip")}

        log = io.StringIO()
        with mock.patch.object(hosted_gate, "gate_step_areas", side_effect=listed), \
                mock.patch.object(hosted_gate, "build_plan", return_value=gate_plan.make_plan(files, *packages)), \
                mock.patch.object(hosted_gate, "engine_test_args", return_value=""), contextlib.redirect_stderr(log):
            rows, _ = hosted_gate.plan(None, everything=False, mac_only=mac_only)
        self.log = log.getvalue()
        return {row["part"]: row["steps"].split(",") for row in rows}

    def test_the_mac_repeats_the_engine_lint_and_unit_tests_when_the_change_differs_on_macos(self):
        for path in ("engine/soyeht-platform/src/power/macos.rs", "engine/soyeht-process/src/lib.rs",
                     "engine/soyeht-ptyd/src/pty.rs", "engine/soyeht-service/src/system.rs",
                     "engine/soyeht-engine/src/keep_awake/policy.rs", "engine/Cargo.lock"):
            with self.subTest(path=path):
                parts = self.planned([path])
                self.assertEqual([step for step in parts["mac"] if not step.startswith("swift:")],
                                 list(hosted_gate.MAC_ENGINE_STEPS))
                self.assertLessEqual(set(hosted_gate.MAC_ENGINE_STEPS), set(parts["engine"]))

    def test_the_mac_has_what_its_engine_steps_need(self):
        for step_id in hosted_gate.MAC_ENGINE_STEPS:
            needed = post_merge_gate.REMOTE_PREREQUISITES.get(step_id)
            self.assertIn(needed, (None, *hosted_gate.MAC_ENGINE_STEPS), step_id)

    def test_another_change_gives_the_mac_no_engine_step_or_no_job(self):
        for files in (gate_list.ENGINE_CORE, ["engine/soyeht-store/src/lib.rs"], ["contracts/protocol.json"]):
            with self.subTest(files=files):
                self.assertEqual({step.split(":")[0] for step in self.planned(files)["mac"]}, {"swift"})
        for files in (gate_list.DOCS_ONLY, ["engine/soyeht-platform/README.md"], gate_list.DESKTOP_ONLY):
            with self.subTest(files=files):
                self.assertNotIn("mac", self.planned(files))

    SWIFT_TESTS = {"swift:check-swift", "swift:engine-binaries", "swift:test-shared"}
    FULL_ON_A_MAC = SWIFT_TESTS | {"swift:test-dictation", "mac-app:build", "ios-app:build"}
    CLIENT = "apps/shared/Sources/SoyehtClient/A.swift"

    def test_a_swift_change_runs_the_full_steps_it_can_break_in_the_place_of_their_stand_ins(self):
        lint, watch, dictation = "swift:format-lint", "swift:watchos-build", "swift:test-dictation"
        for files, tests, apps in (
            ([self.CLIENT], self.SWIFT_TESTS, {lint, dictation, "mac-app:build", "ios-app:build"}),
            (["apps/shared/Sources/SoyehtTheme/A.swift"], self.SWIFT_TESTS, {lint, watch, dictation, "mac-app:build", "ios-app:build"}),
            (["apps/dictation/Sources/A.swift"], None, {lint, dictation, "mac-app:build", "ios-app:build"}),
            (["apps/mac/Sources/A.swift"], None, {lint, "mac-app:build"}),
            (["apps/ios/Sources/A.swift"], self.SWIFT_TESTS, {lint, "ios-app:build"}),
            (gate_list.ENGINE_CORE, {"swift:test-shared-fast"}, None),
        ):
            with self.subTest(files=files):
                parts = self.planned(files)
                self.assertEqual({part: set(ids) for part, ids in parts.items() if part.startswith("mac")},
                                 {part: ids for part, ids in (("mac", tests), ("mac-apps", apps)) if ids})
                # Nothing else of the fast tier is lost, and nothing runs twice.
                steps = [step_id for ids in parts.values() for step_id in ids]
                lost = set(gate_list.listed_steps("fast", files, "--pr-text", "skip")) - set(steps)
                self.assertEqual(lost, {"swift:test-shared-fast", "swift:test-shared-build", "swift:test-shared-changed"} & lost)
                self.assertEqual(bool(lost), "swift:test-shared" in steps)
                self.assertEqual(len(steps), len(set(steps)))

    def test_the_local_fast_gate_has_none_of_the_full_steps(self):
        self.assertFalse(self.FULL_ON_A_MAC & set(gate_list.listed_steps("fast", [self.CLIENT, "apps/mac/Sources/A.swift"])))

    def test_a_pull_request_into_another_branch_has_the_mac_parts_of_its_swift_code_and_nothing_else(self):
        for files in ([self.CLIENT], ["apps/mac/Sources/A.swift"], [self.CLIENT, *gate_list.ENGINE_CORE, *gate_list.DESKTOP_ONLY]):
            with self.subTest(files=files):
                whole = self.planned(files)
                self.assertEqual(self.planned(files, mac_only=True), {part: whole[part] for part in whole if part.startswith("mac")})
        for files in (gate_list.DOCS_ONLY, gate_list.ENGINE_CORE, gate_list.DESKTOP_ONLY):
            with self.subTest(files=files):
                self.assertEqual(self.planned(files, mac_only=True), {})

    def test_the_log_names_every_step_that_is_left_to_the_full_tier_and_why(self):
        for files in (gate_list.DOCS_ONLY, [self.CLIENT], gate_list.ENGINE_CORE, ["scripts/hosted_gate.py"]):
            with self.subTest(files=files):
                steps = {step_id for ids in self.planned(files).values() for step_id in ids}
                named = {step_id for line in self.log.splitlines() for step_id in line.rsplit(": ", 1)[1].split(", ")}
                self.assertEqual(named, set(gate_list.listed_steps("full", files, "--pr-text", "skip")) - steps)
                self.assertRegex(self.log, r"because the editor is measured on a VM of the owner: editor-performance:check\n")
        # The last is a change of the gate, which asks for the full tier: what a hosted runner can run, it runs.
        self.assertEqual(named, {"editor-performance:check", "android-app:build", "android-app:test"})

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
        self.assertEqual({row["part"] for row in parts}, {*hosted_gate.LINUX_PARTS, *hosted_gate.MAC_PARTS, hosted_gate.MAC_PART})
        # It fills the caches of main, and an app build has none.
        self.assertFalse(self.FULL_ON_A_MAC & {step_id for row in parts for step_id in row["steps"].split(",")})
        self.assertEqual(engine_tests, "")
        mac = next(row for row in parts if row["part"] == hosted_gate.MAC_PART)["steps"].split(",")
        self.assertLessEqual(set(hosted_gate.MAC_ENGINE_STEPS), set(mac))
        self.assertIsNone(os.environ.get("SOYEHT_GATE_FILES_FROM"))


class PartOutcomeTests(unittest.TestCase):
    """A red gate says whether a test failed or nothing was tested, as the jobs of GitHub's API tell it."""

    def job(self, conclusion: str, runner: int | None = 7, **steps: str) -> dict:
        return {"id": 5, "run_id": 3, "name": "gate mac", "conclusion": conclusion, "runner_id": runner,
                "steps": [{"name": name, "conclusion": result} for name, result in steps.items()]}

    def test_each_end_of_a_part_is_told_from_the_others(self):
        for job, expected in (
            (self.job("success", checkout="success", Gate="success"), "passed"),
            (self.job("failure", checkout="success", Gate="failure"), "FAILED in a step of the gate"),
            (self.job("failure", checkout="failure", Gate="skipped"), "FAILED outside the gate's steps, at checkout"),
            (self.job("cancelled", checkout="success", Gate="cancelled"), "was stopped (cancelled)"),
            # Whatever GitHub concludes for it, a job that no runner took has none and no step.
            (self.job("cancelled", runner=0), "never ran: no runner took it (cancelled)"),
            (self.job("failure", runner=None), "never ran: no runner took it (failure)"),
        ):
            with self.subTest(expected=expected):
                self.assertTrue(hosted_gate.part_outcome(job).startswith(expected), hosted_gate.part_outcome(job))

    def test_a_part_that_waited_for_a_runner_when_another_failed_is_not_to_be_run_again(self):
        waiting, failed = {**self.job("cancelled", runner=0), "name": "gate mac-apps"}, self.job("failure", Gate="failure")
        self.assertIn("gh run rerun 3 --failed", hosted_gate.report_parts([waiting])[0][0])
        self.assertIn("when another part failed", hosted_gate.report_parts([failed, waiting])[0][1])

    def test_a_run_says_nothing_only_when_a_part_never_ran_and_none_failed(self):
        passed, dropped = self.job("success", Gate="success"), self.job("cancelled", runner=0)
        failed, late, stopped = (self.job(end, Gate=end) for end in ("failure", "timed_out", "cancelled"))
        for jobs, untested in (
            ([passed, dropped], True), ([dropped, dropped], True), ([passed, stopped, dropped], True),
            ([failed, dropped], False), ([late, dropped], False), ([passed, stopped], False), ([passed, failed], False),
            ([passed], False), ([], False), ([passed, {**dropped, "name": "plan"}], False),
        ):
            with self.subTest(jobs=[(job["name"], job["conclusion"], job["runner_id"]) for job in jobs]):
                self.assertEqual(hosted_gate.report_parts(jobs)[1], untested)

    def test_the_command_reports_the_parts_of_the_run_and_no_other_job(self):
        jobs = [self.job("success", Gate="success"), {**self.job("cancelled", runner=0), "name": "gate mac-apps"},
                {**self.job("failure"), "name": "merge-gate (base x)"}, {**self.job("success"), "name": "plan"}]
        output = io.StringIO()
        environment = {"GITHUB_REPOSITORY": "o/r", "GITHUB_RUN_ID": "3"}
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        out = Path(folder.name) / "out"
        with mock.patch.dict(os.environ, environment), contextlib.redirect_stdout(output), \
                mock.patch.object(hosted_gate, "api", return_value=[{"jobs": jobs}]) as api:
            self.assertEqual(hosted_gate.main(["parts", "--out", str(out)]), 0)
        self.assertEqual(out.read_text(), "untested=true\n")
        api.assert_called_once_with("repos/o/r/actions/runs/3/jobs?per_page=100")
        lines = output.getvalue().splitlines()
        self.assertEqual([line.split(":")[0] for line in lines], ["gate mac", "gate mac-apps", "No verdict"])
        self.assertTrue(lines[-1].endswith("gh run rerun 3 --failed"))

    def test_the_names_are_those_of_the_workflow(self):
        self.assertEqual(WORKFLOW.count("\n    name: gate ${{ matrix.part }}\n"), 2)
        for part in (*hosted_gate.LINUX_PARTS, *hosted_gate.MAC_PARTS, hosted_gate.MAC_PART):
            self.assertTrue(hosted_gate.PART_JOB.fullmatch(f"gate {part}"))
        self.assertIn(f"\n      - name: {hosted_gate.GATE_STEP}\n", WORKFLOW)
        self.assertIn("DEVELOPER_DIR: ${{ startsWith(matrix.runner, 'macos') && ", WORKFLOW)


class CacheTests(unittest.TestCase):
    """Main saves the build caches, once a day and for each set of locked dependencies."""

    def plan_command(self, *arguments: str, cached: list[str]) -> tuple[bool, dict[str, str]]:
        """Whether every area was planned, and the lines printed."""
        output, page = io.StringIO(), {"actions_caches": [{"key": key} for key in cached]}
        rows = [{"part": "checks", "runner": "", "steps": ""}, {"part": "engine", "runner": "", "steps": ""}]
        with mock.patch.dict(os.environ, {"GITHUB_REPOSITORY": "o/r"}), contextlib.redirect_stdout(output), \
                mock.patch.object(hosted_gate, "api", return_value=[page]), \
                mock.patch.object(hosted_gate, "plan", return_value=(rows, "-p x")) as plan:
            self.assertEqual(hosted_gate.main(["plan", *arguments]), 0)
        self.planned_base = plan.call_args.args[0]
        return plan.call_args.args[1], dict(line.split("=", 1) for line in output.getvalue().splitlines())

    def test_main_plans_everything_only_when_a_part_has_no_cache_of_the_day(self):
        _, lines = self.plan_command(cached=[])
        keys = [hosted_gate.cache_prefix(part) + lines["day"] for part in hosted_gate.CACHED_PARTS]
        for cached, everything in ((keys, False), (keys[1:], True), ([], True), ([key[:-1] for key in keys], True)):
            with self.subTest(cached=cached):
                self.assertEqual(self.plan_command("--fill-caches", cached=cached)[0], everything)
        self.assertEqual(lines["base"], "")

    def test_a_pull_request_is_planned_against_what_it_merges_into(self):
        with mock.patch.object(hosted_gate, "merges_into", return_value=NEW):
            everything, lines = self.plan_command("--merge", cached=[])
        self.assertEqual((self.planned_base, everything, lines["base"]), (NEW, False, NEW))
        self.assertIn("BASE_OID: ${{ needs.plan.outputs.base }}\n", WORKFLOW)
        self.assertIn("    needs: [plan, parts-outcome, merge-gate, pr-text]\n", WORKFLOW)
        self.assertIn("          gate-base: ${{ needs.plan.outputs.base }}\n", WORKFLOW)
        self.assertIn('gate --result "$GATE" --base "$GATE_BASE"', ACTION)
        self.assertIn("GATE_BASE: ${{ inputs.gate-base }}\n", ACTION)

    def test_a_part_that_compiles_has_the_prefix_of_its_cache(self):
        rows = json.loads(self.plan_command(cached=[])[1]["parts"])
        self.assertEqual([row["cache"] for row in rows], ["", hosted_gate.cache_prefix("engine")])

    def test_the_key_follows_every_lockfile_and_the_toolchain(self):
        locked = subprocess.run(["git", "ls-files", "*Cargo.lock"], cwd=hosted_gate.ROOT, capture_output=True, text=True)
        self.assertEqual(set(hosted_gate.CACHE_INPUTS), {"rust-toolchain.toml", *locked.stdout.split()})
        root = Path(self.enterContext(tempfile.TemporaryDirectory()))
        for path in hosted_gate.CACHE_INPUTS:
            (root / path).parent.mkdir(parents=True, exist_ok=True)
            (root / path).write_text("1")
        keys = {hosted_gate.cache_prefix("engine", root), hosted_gate.cache_prefix("mac", root)}
        for path in hosted_gate.CACHE_INPUTS:
            (root / path).write_text("2")
            keys.add(hosted_gate.cache_prefix("engine", root))
        self.assertEqual(len(keys), 2 + len(hosted_gate.CACHE_INPUTS))

    def test_only_main_saves_a_cache_and_never_a_target_directory(self):
        self.assertEqual(re.findall(r"uses: actions/cache(\S*)@", WORKFLOW), ["/restore", "/save"])
        save = WORKFLOW.split("- name: Save the build cache\n")[1].split("\n      - ")[0]
        self.assertIn("if: github.ref == 'refs/heads/main' && !cancelled()", save)
        self.assertNotIn("/target", WORKFLOW)
        self.assertIn("cancel-in-progress: ${{ github.event_name == 'pull_request' }}", WORKFLOW)
        self.assertIn("fail-fast: ${{ github.event_name == 'pull_request' }}", WORKFLOW)


class WorkflowTests(unittest.TestCase):
    """What the workflow must keep saying for the script above to be right."""

    def verdict(self, **environment: str) -> int:
        script = re.search(r"- name: Verdict\n.*?run: \|\n(.*)", WORKFLOW, re.DOTALL)[1]
        return self.shell(script, **environment)

    def shell(self, script: str, **environment: str) -> int:
        return subprocess.run(["bash", "-e", "-c", script], env={"PATH": "/usr/bin:/bin", **environment},
                              capture_output=True).returncode

    def test_the_verdict_passes_only_when_both_passed(self):
        for named_waiting, gate, text, passes in (
            ("false", "success", "success", True), ("true", "success", "success", True),
            ("false", "success", "failure", False), ("false", "failure", "success", False),
            ("false", "", "success", False), ("false", "success", "skipped", False),
            # A gate that runs passes only under the other name.
            ("true", "waiting", "success", True), ("true", "waiting", "failure", False),
            ("false", "waiting", "success", False), ("true", "", "success", False), ("", "", "", False),
        ):
            with self.subTest(named_waiting=named_waiting, gate=gate, text=text):
                self.assertEqual(self.verdict(NAMED_WAITING=named_waiting, GATE=gate, TEXT=text) == 0, passes)

    def test_only_a_text_that_passed_waits_and_a_failed_one_is_called_check_all(self):
        name = re.search(r"\n    name: check-all\$\{\{ (.*) \}\}\n", WORKFLOW)[1]
        waiting = re.search(r"NAMED_WAITING: \$\{\{ (.*) \}\}\n", WORKFLOW)[1]
        for text in ("success", "failure", "cancelled", "skipped"):
            for gate in ("waiting", "success", "failure", ""):
                with self.subTest(text=text, gate=gate):
                    waits = text == "success" and gate == "waiting"
                    contexts = {"needs.pr-text.result": text, "needs.pr-text.outputs.gate": gate}
                    self.assertEqual(evaluate(name, contexts), " (waiting for merge-gate)" if waits else "")
                    self.assertEqual(evaluate(waiting, contexts), waits)
                    self.assertEqual(self.verdict(NAMED_WAITING=str(waits).lower(), GATE=gate, TEXT=text) == 0,
                                     text == "success" and gate in ("success", "waiting"))

    def test_the_gate_reads_no_text_of_the_pull_request(self):
        gate = WORKFLOW.split("\n  plan:\n")[1].split("\n  pr-text:\n")[0]
        self.assertEqual(gate.count('--pr-text skip --only "$STEPS"'), gate.count("bash scripts/check_all.sh"))
        self.assertNotIn("FORBIDDEN_TERMS", gate)

    def test_the_gate_is_green_only_when_the_plan_and_every_part_are(self):
        script = re.search(r"- name: Every part passed\n.*?run: \|\n(.*?)\n  #", WORKFLOW, re.DOTALL)[1]
        self.assertIn("needs: [plan, part, parts-outcome]", WORKFLOW)
        for plan in ("success", "failure", "cancelled", "skipped", ""):
            for parts in ("success", "failure", "cancelled", "skipped", ""):
                with self.subTest(plan=plan, parts=parts):
                    code = self.shell(script, PLAN=plan, PARTS=parts)
                    self.assertEqual(code == 0, plan == parts == "success")

    def test_a_part_that_never_ran_gives_no_verdict_and_anything_else_does(self):
        conditions = {job: re.search(rf"\n  {job}:\n.*?\n    if: (.*?)\n", WORKFLOW, re.DOTALL)[1]
                      for job in ("parts-outcome", "merge-gate", "check-all")}
        base = {"always()": True, "github.event_name": "pull_request", "github.event.pull_request.base.ref": "main",
                "github.event.pull_request.state": "open", "needs.plan.result": "success"}
        for part, untested, asks, judges in (
            ("success", "", False, True), ("failure", "false", True, True), ("cancelled", "false", True, True),
            ("cancelled", "true", True, False),
            ("cancelled", "", True, True),  # what became of it could not be read: red
        ):
            with self.subTest(part=part, untested=untested):
                contexts = {**base, "needs.part.result": part, "needs.parts-outcome.outputs.untested": untested}
                self.assertEqual({job: bool(evaluate(text, contexts)) for job, text in conditions.items()},
                                 {"parts-outcome": asks, "merge-gate": judges, "check-all": judges})
        self.assertIn('hosted_gate.py parts --out "$GITHUB_OUTPUT"', WORKFLOW)

    def test_the_name_of_the_gate_job_carries_its_base(self):
        name = re.search(r"name: merge-gate\$\{\{ github\.event\.pull_request && format\('(.*?)', (\S+) \|\| '(\S+)'\)", WORKFLOW)
        self.assertEqual(name[2], "needs.plan.outputs.base")
        for base in (OLD, name[3]):  # the second when the plan failed: a name nobody reads would hide the failure
            self.assertTrue(hosted_gate.GATE_CHECK.fullmatch("merge-gate" + name[1].format(base)))

    def test_the_plan_and_the_parts_check_out_the_one_merge_commit_of_the_run(self):
        jobs = WORKFLOW.split("\n  plan:\n")[1].split("\n  parts-outcome:\n")[0]
        self.assertEqual(len(re.findall(r"uses: actions/checkout@", jobs)), 2)
        self.assertIsNone(re.search(r"^\s+ref:", jobs, re.MULTILINE), "a ref can move between two jobs")

    def test_the_workflow_has_no_more_rights_than_reading(self):
        self.assertEqual(re.findall(r"permissions:\n((?:  .*\n)+)", WORKFLOW), ["  contents: read\n"])
        self.assertNotIn("pull_request_target", WORKFLOW)
        for text in (WORKFLOW, ACTION):
            for action in re.findall(r"uses: (\S+)", text):
                self.assertRegex(action, r"^(\./\.github/actions/\S+|actions/[\w/-]+@[0-9a-f]{40})$")


if __name__ == "__main__":
    unittest.main()
