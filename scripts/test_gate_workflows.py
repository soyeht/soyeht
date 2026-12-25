"""The CI workflows and actions keep no step list of their own: they call scripts/check_all.sh."""

from __future__ import annotations

import re
import unittest
from pathlib import Path


ROOT = Path(__file__).resolve().parents[1]
WORKFLOWS = ROOT / ".github/workflows"
ACTIONS = ROOT / ".github/actions"
GATE_CALL = re.compile(r"\bbash\s+scripts/check_all\.sh\b")
# Commands that are gate steps; a workflow running one keeps a second list.
OWN_STEPS = re.compile(
    r"\bunittest\b"
    r"|\bcargo\s+(?:fmt|clippy|build|test)\b"
    r"|\bswift\s+(?:format|test)\b"
    r"|\bnpm\s+(?:run|test)\b"
    r"|\bscripts/(?!check_all\.sh\b)[\w./-]+\.(?:py|sh)\b"
    r"|\bcontracts/generate\.py\b"
)


# A scheduled monitor is no part of the merge gate: it watches something outside the tree and runs
# no step of it. Each is named with the one script call it may make; anything else in it is still a
# gate step and fails, and it must run only on a schedule or by hand.
MONITORS = {
    "update-manifest-expiry.yml":
        "uv run python scripts/release_manifest.py check-expiry --allow-unpublished",
}
# What the hosted check runs beside the gate and is no step of it. Only its files may call it.
HOSTED_HELPER = re.compile(r"\buv run python scripts/hosted_gate\.py (?:plan|parts|event|unchanged|gate)\b")
HOSTED_HELPER_FILES = ("check-all.yml", "pr-text/action.yml")
MONITOR_TRIGGERS = {"schedule", "workflow_dispatch"}
ON_KEY = re.compile(r"""^(?:on|"on"|'on')\s*:(?P<inline>.*)$""")
NAME = re.compile(r"[A-Za-z_][A-Za-z_-]*")


def triggers(text: str) -> set[str]:
    """The events a workflow runs on: `on: push`, `on: [push, pull_request]`, `on: {push: ...}` (every
    word of an inline value counts, so none can hide) and the keys of a block `on:` (the keys at its
    first indentation, or its `- name` items), whatever the form."""
    lines = [line.split(" #")[0].rstrip() for line in text.splitlines() if line.strip() and not line.lstrip().startswith("#")]
    found: set[str] = set()
    for number, line in enumerate(lines):
        match = ON_KEY.match(line)
        if not match:
            continue
        found.update(NAME.findall(match["inline"]))
        indent = None
        for after in lines[number + 1 :]:
            width = len(after) - len(after.lstrip())
            if width == 0:
                break
            indent = width if indent is None else indent
            if width == indent:
                item = re.match(r"\s*(?:-\s+)?[\"']?(?P<name>[A-Za-z_][A-Za-z_-]*)", after)
                found.add(item["name"]) if item else None
    return found


def gate_list_problems(name: str, text: str) -> list[str]:
    commands = "\n".join(
        line for line in text.splitlines() if not line.lstrip().startswith("#")
    )
    if name in HOSTED_HELPER_FILES:
        commands = HOSTED_HELPER.sub("", commands)
    if name in MONITORS:
        problems = [
            f"{name}: runs its own gate step `{found.group()}`; add it to scripts/check_all.sh"
            for found in OWN_STEPS.finditer(commands.replace(MONITORS[name], ""))
        ]
        if MONITORS[name] not in commands:
            problems.append(f"{name}: does not run `{MONITORS[name]}`")
        found = triggers(commands)
        if not found or found - MONITOR_TRIGGERS:
            problems.append(
                f"{name}: a monitor runs only on {sorted(MONITOR_TRIGGERS)}, not on {sorted(found - MONITOR_TRIGGERS) or 'no trigger'}"
            )
        return problems
    problems = [
        f"{name}: runs its own gate step `{found.group()}`; add it to scripts/check_all.sh"
        for found in OWN_STEPS.finditer(commands)
    ]
    if not GATE_CALL.search(commands):
        problems.append(f"{name}: does not run bash scripts/check_all.sh")
    return problems


def evaluate(expression: str, contexts: dict[str, object]):
    """A workflow expression of `==`, `!=`, `!`, `&&`, `||` and brackets, with a value for each context it reads."""
    names = "|".join(map(re.escape, sorted(contexts, key=len, reverse=True)))  # a name can begin another
    expression = re.sub(names, lambda name: repr(contexts[name[0]]), expression)
    expression = re.sub(r"!(?!=)", " not ", expression).replace("&&", "and").replace("||", "or")
    return eval(expression, {"__builtins__": {}})


class GateWorkflowTests(unittest.TestCase):
    def test_a_gate_starts_only_for_main_and_when_the_base_becomes_main(self):
        """A gate only for main and when the base becomes main; into another branch the Mac parts alone; an edited
        text neither, in a group of its own, so that it cancels none. A pull request that closes cancels its parts."""
        workflow = (WORKFLOWS / "check-all.yml").read_text()
        starts = {job: re.search(rf"\n  {job}:\n(?:    (?:#|name:|needs:).*\n)*    if: \"?(.*?)\"?\n", workflow)[1]
                  for job in ("plan", "part", "stacked-part", "merge-gate")}
        group = re.search(r"\n  group: check-all-\$\{\{ github\.event\.pull_request\.number \|\| github\.ref \}\}\$\{\{ (.*) \}\}\n", workflow)[1]
        self.assertIn("\n  cancel-in-progress: ${{ github.event_name == 'pull_request' }}\n", workflow)
        events = re.search(r"\n    types: \[(.*)\]\n", workflow)[1].split(", ")
        scope = re.search(r"\n          SCOPE: \$\{\{ (.*?) \}\}\n", workflow)[1]
        lookup = re.search(r"\n  pr-text:\n.*?\n          gate: \$\{\{ (.*?) \}\}\n", workflow, re.DOTALL)[1]
        verdict = re.search(r"\n  check-all:\n.*?\n          gate: \$\{\{ (.*?) \}\}\n", workflow, re.DOTALL)[1]
        below = {"ref": {"from": "below"}}
        gate, macs, text, closed = ["part", "merge-gate"], ["stacked-part"], [], ()
        for event, base, action, changed_base, expected in (
            ("push", None, None, None, gate),
            ("pull_request", "main", "opened", None, gate), ("pull_request", "below", "opened", None, macs),
            ("pull_request", "main", "synchronize", None, gate), ("pull_request", "below", "synchronize", None, macs),
            ("pull_request", "main", "reopened", None, gate), ("pull_request", "below", "reopened", None, macs),
            # An edit of the text, and one of the base: to main, and away from it or between two others.
            ("pull_request", "main", "edited", None, text), ("pull_request", "below", "edited", None, text),
            ("pull_request", "main", "edited", below, gate), ("pull_request", "below", "edited", below, macs),
            ("pull_request", "main", "closed", None, closed), ("pull_request", "below", "closed", None, closed),
        ):
            self.assertIn(action or events[0], events)
            for parts in ("[]", "[{}]") if expected is macs else ("[{}]",):
                with self.subTest(event=event, base=base, action=action, changed_base=changed_base, parts=parts):
                    contexts = {"github.event_name": event, "github.event.pull_request.base.ref": base,
                                "github.event.action": action, "github.event.changes.base": changed_base}
                    planned = bool(evaluate(starts["plan"], contexts))
                    self.assertEqual(planned, expected in (gate, macs))
                    needs = {**contexts, "always()": True, "needs.plan.outputs.parts": parts,
                             "needs.parts-outcome.outputs.untested": "",
                             "needs.plan.result": "success" if planned else "skipped"}
                    # A job whose `needs` was skipped is skipped, unless its condition says `always()`.
                    ran = [job for job in ("part", "stacked-part", "merge-gate")
                           if (planned or job == "merge-gate") and evaluate(starts[job], needs)]
                    self.assertEqual(ran, list(expected) if parts != "[]" else [])
                    self.assertEqual(evaluate(group, contexts), "-text" if expected is text else "")
                    self.assertEqual(evaluate(scope, contexts), "--mac-only" if base == "below" else "")
                    if expected is closed:  # `pr-text` and `check-all` do not run for it
                        continue
                    # Without a gate of its own, a run looks for the one of an earlier run.
                    self.assertEqual(evaluate(lookup, contexts), "" if expected is gate else "lookup")
                    merged = {"needs.merge-gate.result": "failure" if "merge-gate" in ran else "skipped"}
                    self.assertEqual(evaluate(verdict, merged), "failure" if expected is gate else "lookup")

    def test_what_follows_the_plan_takes_the_decision_from_it(self):
        workflow = (WORKFLOWS / "check-all.yml").read_text()
        gate = re.search(r"\n  merge-gate:\n.*?\n    if: (.*?)\n", workflow, re.DOTALL)[1]
        for base, plan, runs in (("main", "success", True), ("main", "failure", True), ("main", "cancelled", True),
                                 ("main", "skipped", False), ("below", "failure", False), ("below", "success", False)):
            with self.subTest(base=base, plan=plan):
                contexts = {"always()": True, "needs.parts-outcome.outputs.untested": "", "needs.plan.result": plan,
                            "github.event_name": "pull_request",
                            "github.event.pull_request.base.ref": base}
                self.assertEqual(evaluate(gate, contexts), runs)

    def test_the_parts_of_a_stacked_pull_request_are_the_same_jobs_and_no_verdict_waits_for_them(self):
        workflow = (WORKFLOWS / "check-all.yml").read_text()
        part, stacked = (re.search(rf"\n  {job}:\n(.*?)\n  [a-z#]", workflow, re.DOTALL)[1] for job in ("part", "stacked-part"))
        for key in ("strategy", "env", "steps"):
            self.assertIn(f"\n    {key}: &part-{key}\n", part)
            self.assertIn(f"\n    {key}: *part-{key}", stacked)
        for line in ("name: gate ${{ matrix.part }}", "needs: plan", "runs-on: ${{ matrix.runner }}", "timeout-minutes: 120"):
            self.assertIn(line, part)
            self.assertIn(line, stacked)
        self.assertFalse([needs for needs in re.findall(r"\n    needs: (.*)", workflow) if "stacked" in needs])

    def test_a_hosted_mac_runs_three_swift_tests_at_a_time_and_says_when_xcode_lost_the_limit(self):
        """Swift Testing reads the limit from an experimental variable: one it no longer knows, or one misspelled
        here, changes nothing and says nothing. So the parts look for the same name in Xcode before the gate."""
        workflow = (WORKFLOWS / "check-all.yml").read_text()
        part = re.search(r"\n  part:\n(.*?)\n  [a-z#]", workflow, re.DOTALL)[1]
        env, steps = part.split("\n    steps: &part-steps\n")
        name, value = re.search(r"\n      (SWT_\w+): \$\{\{ (.*) \}\}", env.split("\n    env: &part-env\n")[1]).groups()
        on_a_mac = "startsWith(matrix.runner, 'macos')"
        self.assertEqual([evaluate(value, {on_a_mac: mac}) for mac in (True, False)], ["3", ""])
        steps = re.split(r"\n(?=      - )", steps)
        looks = [step for step in steps if f"grep -x {name}" in step.splitlines()[-1].strip().split(" | ")]
        self.assertEqual(len(looks), 1)
        self.assertIn(f"\n        if: {on_a_mac}\n", looks[0])
        self.assertIn('strings -a "$DEVELOPER_DIR/', looks[0])
        self.assertTrue(steps[steps.index(looks[0]) + 1].startswith("      - name: Gate\n"))

    def test_no_workflow_compares_with_the_base_commit_of_the_event(self):
        # GitHub leaves it where main was when the pull request was opened. The checkout merges into main as it is
        # now, so what landed in between would count as the pull request's (`hosted_gate.merges_into`).
        stale = re.compile(r"\bbase\s*(?:\.\s*sha\b|\[\s*['\"]sha)")
        self.assertTrue(stale.search("BASE_OID: ${{ github.event.pull_request.base.sha }}"))
        self.assertEqual([str(path.relative_to(ROOT)) for directory in (WORKFLOWS, ACTIONS)
                          for path in sorted(directory.rglob("*.y*ml")) if stale.search(path.read_text())], [])

    def test_every_workflow_delegates_to_check_all(self):
        problems = [
            problem
            for path in sorted(WORKFLOWS.glob("*.y*ml"))
            for problem in gate_list_problems(path.name, path.read_text())
        ]
        actions = sorted(ACTIONS.rglob("*.y*ml"))
        self.assertTrue(actions)
        for path in actions:
            problems += gate_list_problems(path.relative_to(ACTIONS).as_posix(), path.read_text())
        self.assertEqual(problems, [])

    def test_a_workflow_with_its_own_steps_is_rejected(self):
        drifted = (
            "steps:\n"
            "  - run: cargo test --locked --workspace\n"
            "  - run: uv run python scripts/e2e.py --report r.json\n"
            "  # bash scripts/check_all.sh only in a comment\n"
        )
        problems = gate_list_problems("drifted.yml", drifted)
        self.assertEqual(len(problems), 3)
        self.assertIn("does not run bash scripts/check_all.sh", problems[-1])

    def test_a_monitor_runs_only_its_one_script_and_only_off_the_merge_path(self):
        name = "update-manifest-expiry.yml"
        call = MONITORS[name]
        monitor = f"on:\n  schedule:\n    - cron: '1 2 * * 1'\njobs:\n  j:\n    steps:\n      - run: {call}\n"
        self.assertEqual(gate_list_problems(name, monitor), [])
        self.assertEqual(len(gate_list_problems(name, monitor + "      - run: cargo test\n")), 1)
        self.assertEqual(len(gate_list_problems(name, monitor + "      - run: uv run python scripts/e2e.py\n")), 1)
        body = monitor.split("jobs:", 1)[1]
        for bypass in ("on: [push]", "on: pull_request", "on: [schedule, pull_request_target]", "on: {push: {branches: [main]}}",
                       "on:\n  workflow_run:\n    workflows: [x]", "on:\n  - push", "on:\n  schedule:\n    - cron: '1 2 * * 1'\n  push:"):
            self.assertTrue(
                [p for p in gate_list_problems(name, bypass + "\njobs:" + body) if "a monitor runs only" in p], bypass
            )
        for allowed in ("on: workflow_dispatch", "on: [schedule, workflow_dispatch]", "on:\n  workflow_dispatch:\n  schedule:\n    - cron: '1 2 * * 1'"):
            self.assertEqual(gate_list_problems(name, allowed + "\njobs:" + body), [], allowed)
        self.assertIn("does not run", "\n".join(gate_list_problems(name, "on:\n  schedule:\n")))
        # The same call in a workflow that is not a named monitor is a gate step.
        self.assertEqual(len(gate_list_problems("other.yml", monitor)), 2)

    def test_the_hosted_helper_is_called_only_from_the_hosted_check(self):
        call = "  - run: uv run python scripts/hosted_gate.py gate\n  - run: bash scripts/check_all.sh --pr-text only\n"
        self.assertEqual(len(gate_list_problems("another.yml", call)), 1)
        for name in HOSTED_HELPER_FILES:
            self.assertEqual(gate_list_problems(name, call), [])
            self.assertEqual(len(gate_list_problems(name, call + "  - run: cargo test\n")), 1)

    def test_tool_setup_is_not_a_gate_step(self):
        setup = (
            "  - run: npm ci --prefix scripts/quality --ignore-scripts\n"
            "  - run: bash scripts/check_all.sh --base \"$BASE_OID\"\n"
        )
        self.assertEqual(gate_list_problems("ok.yml", setup), [])


if __name__ == "__main__":
    unittest.main()
