import copy
import json
import re
import unittest
from pathlib import Path

from client_policy import pascal
from generate import render
from generated_header import header_text
from move_rules import RUST_OUTPUT, SECRET_NAMES, validate, validate_limits, validate_names, validate_texts

ROOT = Path(__file__).resolve().parent
SCHEMA = json.loads((ROOT / "protocol.json").read_text())
VECTOR = json.loads((ROOT / "vectors/move.json").read_text())
CONTRACT = (ROOT.parent / "docs/contracts/26-move-session-between-machines.md").read_text()
UNITS = {"MiB": 1024 * 1024}


def matches(pattern, name):
    """The rule of section 5.4: `*` is any run of characters, and case does not matter."""
    expression = ".*".join(re.escape(part) for part in pattern.lower().split("*"))
    return re.fullmatch(expression, name.lower()) is not None


class MoveRulesTests(unittest.TestCase):
    def test_the_generated_list_is_the_contracts_list_in_the_contracts_order(self):
        generated = render(SCHEMA)[RUST_OUTPUT]
        self.assertTrue(generated.startswith(f"// {header_text('contracts/protocol.json')}\n"))
        listed = re.search(r"SECRET_NAMES: \[&str; (\d+)\] = \[(.*?)\];", generated, re.S)
        names = re.findall(r'"([^"]*)"', listed.group(2))
        self.assertEqual(names, SCHEMA[SECRET_NAMES])
        self.assertEqual(int(listed.group(1)), len(names))

    def test_the_prose_of_the_contract_names_the_same_patterns(self):
        """Section 5.4 lists the patterns for the reader; the section of the schema is the rule."""
        paragraph = CONTRACT.split("The names are compared\n  without regard to case:", 1)[1].split("For a tracked file", 1)[0]
        written = [name for name in re.findall(r"`([^`]+)`", paragraph)]
        self.assertEqual(written, SCHEMA[SECRET_NAMES])

    def test_a_name_pattern_is_lower_case_and_listed_once(self):
        for bad in ([], [".Env"], ["a/b"], [".env", ".env"], ["id_?"], [7]):
            with self.assertRaises(ValueError, msg=bad):
                validate_names(bad)
        validate_names(SCHEMA[SECRET_NAMES])

    def test_the_vector_names_are_decided_by_the_listed_patterns(self):
        for case in VECTOR["secretNames"]:
            found = any(matches(pattern, case["name"]) for pattern in SCHEMA[SECRET_NAMES])
            self.assertEqual(found, case["secret"], f"{case['name']} ({case['note']})")
        # Every pattern has a name in the vector that only it matches.
        for pattern in SCHEMA[SECRET_NAMES]:
            alone = [
                case["name"]
                for case in VECTOR["secretNames"]
                if matches(pattern, case["name"]) and case["secret"]
            ]
            self.assertTrue(alone, f"{pattern} has no case in contracts/vectors/move.json")

    def test_every_refusal_has_its_words_and_the_vector_says_them(self):
        texts = SCHEMA["x-clientPolicy"]["texts"]
        listed = [case["reason"] for case in VECTOR["refusals"]]
        self.assertEqual(listed, SCHEMA["$defs"]["MoveRefusal"]["enum"])
        for case in VECTOR["refusals"]:
            self.assertEqual(case["key"], "moveRefusal" + pascal(case["reason"]))
            said = texts[case["key"]]
            for name, value in case["fills"].items():
                said = said.replace("{" + name + "}", value)
            self.assertEqual(said, case["text"], case["reason"])
            self.assertNotRegex(case["text"], r"\{[a-zA-Z]+\}", f"{case['reason']} leaves a value unfilled")

    def test_the_vector_says_the_banner_and_the_warnings_of_the_texts(self):
        """Contract 26, section 10.5: `{machine}` of the banner is the computer the move goes to, and
        `moveThisComputer`, which stands for a name that is not known, opens a sentence with a capital."""
        texts = SCHEMA["x-clientPolicy"]["texts"]
        this = texts["moveThisComputer"]

        def said(template, machine):
            text = template.replace("{machine}", machine or this)
            opens = machine is None and template.startswith("{machine}")
            return text[0].upper() + text[1:] if opens else text

        for case in VECTOR["unfinished"]:
            self.assertIn(case["state"], SCHEMA["$defs"]["MoveState"]["enum"])
            machine = case["peer"] if case["side"] == "source" else case["here"]
            self.assertEqual(said(texts["moveUnfinished"], machine), case["text"])
        self.assertEqual({case["side"] for case in VECTOR["unfinished"]}, set(SCHEMA["$defs"]["MoveSide"]["enum"]))
        for case in VECTOR["warnings"]:
            template = texts["moveWarning" + pascal(case["kind"])].replace("{mode}", case.get("subject", ""))
            self.assertEqual(said(template, case["here"]), case["text"])

    def test_a_missing_word_or_an_unknown_value_fails_the_generator(self):
        for key in ("moveRefusalTooLarge", "moveWarningFolderShared", "moveProgressPacking", "moveRefusalOther"):
            changed = copy.deepcopy(SCHEMA)
            del changed["x-clientPolicy"]["texts"][key]
            with self.assertRaises(ValueError, msg=key):
                validate_texts(changed)
        changed = copy.deepcopy(SCHEMA)
        changed["x-clientPolicy"]["texts"]["moveDone"] = "Moved to {computer}."
        with self.assertRaises(ValueError):
            validate_texts(changed)
        validate(SCHEMA)

    def test_the_limits_agree_with_one_another(self):
        for broken in ({"moveParts": 95}, {"moveGitBytes": 100 * 1024 * 1024}, {"moveListedFiles": 3000}):
            limits = {**SCHEMA["x-limits"], **broken}
            with self.assertRaises(ValueError, msg=broken):
                validate_limits(limits)
        validate_limits(SCHEMA["x-limits"])

    def test_the_limits_are_the_ones_the_contract_tabulates(self):
        rows = re.findall(r"^\| `(move[A-Za-z]+)` \| (\d+)(?: (MiB))? \|", CONTRACT, re.M)
        written = {name: int(number) * UNITS.get(unit, 1) for name, number, unit in rows}
        found = {name: value for name, value in SCHEMA["x-limits"].items() if name.startswith("move")}
        self.assertEqual(found, written)

    def test_the_rules_both_carriers_share_are_the_contracts(self):
        self.assertEqual(
            SCHEMA["x-clientPolicy"]["move"],
            {"partsInFlight": 2, "partRetries": 3, "partPauseMs": 500, "progressMs": 250,
             "forceReleaseAfterMs": 120000, "commitWaitMs": 30000, "retryPauseMs": 1000,
             "updateWaitMs": 1000},
        )

    def test_the_carriers_cases_name_the_methods_states_and_reasons_the_schema_has(self):
        """Contract 26, section 10.1: the order of the carrier's calls is the vector's, so a name it
        uses must be one the schema has, and every part of a case must be one the scenario makes. The
        cases with nobody to ask at the other end (`alone`) are read by the same rules."""
        carrier = VECTOR["carrier"]
        methods = {name for name in SCHEMA["x-methods"] if name.startswith("move.")}
        states = set(SCHEMA["$defs"]["MoveState"]["enum"])
        reasons = set(SCHEMA["$defs"]["MoveRefusal"]["enum"])
        parts = {
            f"{kind} {index}"
            for kind, count in carrier["scenario"]["artifacts"].items()
            for index in range(count)
        }
        actions = {"check", "run", "finish", "cancel", "force"}
        alone = VECTOR["alone"]["cases"]
        cases = [(case, actions) for case in carrier["cases"]]
        cases += [(case, actions | {"cancelAlone", "forceAlone"}) for case in alone]
        names = [case["name"] for case, _ in cases]
        self.assertEqual(len(names), len(set(names)), "a case name is used twice")
        for case, actions in cases:
            name = case["name"]
            for call in case["calls"]:
                if call != "parts":
                    end, method = call.split(" ")
                    self.assertIn(end, ("source", "target"), name)
                    self.assertIn(method, methods, name)
            self.assertEqual("parts" in case["calls"], bool(case.get("parts")), name)
            self.assertLessEqual(set(case.get("parts", {})) - parts, set(), name)
            for action in case["actions"]:
                self.assertTrue(action in actions or re.fullmatch(r"wait:\d+", action), f"{name}: {action}")
            self.assertEqual(len(case["actions"]), len(case["outcomes"]), name)
            start = case.get("start", {})
            for state in (*case.get("states", {}).values(), start.get("source"), start.get("target")):
                if state is not None:
                    self.assertIn(state, states, name)
            for outcome in case["outcomes"]:
                for reason in outcome.get("reasons", []):
                    # `unknown` is how both carriers name a reason their build has never heard of.
                    self.assertIn(reason, reasons | {"unknown"}, name)
            for fault in case.get("faults", []):
                end, method, *_ = fault["on"].split(" ")
                self.assertIn(end, ("source", "target"), name)
                self.assertIn(method, methods, name)
        for offer in VECTOR["alone"]["offers"]:
            self.assertIn(offer["state"], states, offer)
            self.assertIn(offer["side"], SCHEMA["$defs"]["MoveSide"]["enum"], offer)
        pauses = {outcome.get("at") for case, _ in cases for outcome in case["outcomes"]}
        for offer in VECTOR["alone"]["pauses"]:
            self.assertIn(offer["at"], pauses, offer)
        for offer in (*VECTOR["alone"]["offers"], *VECTOR["alone"]["pauses"]):
            self.assertLessEqual(set(offer["offers"]), {"finish", "cancel", "force"}, offer)
        # Every method the carrier sends is in a case, so the vector is the whole of its order.
        sent = {call.split(" ")[1] for case in carrier["cases"] for call in case["calls"] if call != "parts"}
        carried = {"move.check", "move.target.check", "move.prepare", "move.receive", "move.materialize",
                   "move.commit", "move.start", "move.cancel", "move.status"}
        self.assertEqual(sent, carried)

    def test_the_row_and_the_choice_of_the_sheet_are_said_in_the_schemas_words(self):
        """Contract 26, section 10.2: a reason of the `menu` cases is a shared text filled with a computer
        of the case, and every reason a pane or a computer can give has a case."""
        texts = SCHEMA["x-clientPolicy"]["texts"]
        keys = {"moveNoComputers", "moveUnreachable", "moveRefusalEngineTooOld", "moveRefusalNotAnAgentPane",
                "moveRefusalAlreadyMoved", "moveRefusalAlreadyMoving"}
        said = set()
        cases = VECTOR["menu"]["cases"]
        self.assertEqual(len(cases), len({case["name"] for case in cases}), "a case name is used twice")
        for case in cases:
            name = case["name"]
            self.assertIn(case["pane"]["mode"], SCHEMA["$defs"]["PaneMode"]["enum"], name)
            self.assertFalse(case["offered"] and case["reason"], name)
            if case["reason"] is None:
                continue
            computers = [case["source"], *case["others"]]
            names = [computer["name"] for computer in computers] + [case["pane"]["movedTo"] or ""]
            found = {
                key for key in keys for machine in names
                if texts[key].replace("{machine}", machine) == case["reason"]
            }
            self.assertEqual(len(found), 1, f"{name}: {case['reason']}")
            said |= found
        self.assertEqual(said, keys)
        for case in VECTOR["preselected"]["cases"]:
            ready = set()
            for step in case["steps"]:
                if step["does"] == "ready":
                    ready.add(step["computer"])
                self.assertIn(step["does"], ("ready", "refused", "failed", "picked", "asksAgain"), case["name"])
                self.assertIn(step["chosen"], ready | {None}, case["name"])
                self.assertIn(step["computer"], {None, *range(case["computers"])}, case["name"])

    def test_a_part_fits_what_a_client_holds_of_a_response(self):
        """Contract 26, section 8.4: the parts in flight stay inside the response attachments policy."""
        policy = SCHEMA["x-clientPolicy"]
        held = policy["move"]["partsInFlight"] * SCHEMA["x-limits"]["movePartBytes"]
        self.assertLessEqual(held, policy["responseAttachments"]["bytes"])
        self.assertLessEqual(policy["move"]["partsInFlight"], policy["responseAttachments"]["transfers"])


if __name__ == "__main__":
    unittest.main()
