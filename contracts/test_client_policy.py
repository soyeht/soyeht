import copy
import json
import unittest
from pathlib import Path

from generated_header import header_text
from client_policy import RUST_OUTPUT, SWIFT_OUTPUT, TS_OUTPUT, render_client_policy, validate

ROOT = Path(__file__).resolve().parent
SCHEMA = json.loads((ROOT / "protocol.json").read_text())
HEADER = f"// {header_text('contracts/protocol.json')}\n"


class ClientPolicyTests(unittest.TestCase):
    def test_every_output_renders_from_the_one_section(self):
        outputs = render_client_policy(SCHEMA, HEADER)
        self.assertEqual(set(outputs), {RUST_OUTPUT, SWIFT_OUTPUT, TS_OUTPUT})
        policy = SCHEMA["x-clientPolicy"]
        self.assertIn(
            f"pub const REQUEST_TIMEOUT_MS: u64 = {policy['timeouts']['requestTimeoutMs']};",
            outputs[RUST_OUTPUT],
        )
        self.assertIn(
            f"static let requestTimeoutMs = {policy['timeouts']['requestTimeoutMs']}",
            outputs[SWIFT_OUTPUT],
        )
        self.assertIn('"requestTimeoutMs"', outputs[TS_OUTPUT])

    def test_a_control_character_of_the_typed_sequences_is_escaped_for_rust_and_swift(self):
        outputs = render_client_policy(SCHEMA, HEADER)
        self.assertIn(
            r'pub const RENDERED_INPUT_PASTE_START: &str = "\u{001b}[200~";', outputs[RUST_OUTPUT]
        )
        self.assertIn(
            r'static let renderedInputPasteEnd = "\u{001b}[201~"', outputs[SWIFT_OUTPUT]
        )
        self.assertIn(r'static let renderedInputSubmit = "\r"', outputs[SWIFT_OUTPUT])

    def test_every_pane_action_has_one_key_and_the_clients_get_it(self):
        outputs = render_client_policy(SCHEMA, HEADER)
        shortcuts = SCHEMA["x-clientPolicy"]["paneShortcuts"]
        self.assertIn("pub enum PaneShortcut", outputs[RUST_OUTPUT])
        self.assertIn("public enum PaneShortcut", outputs[SWIFT_OUTPUT])
        self.assertIn('case .splitRight: "|"', outputs[SWIFT_OUTPUT])
        self.assertIn('case .nextWorkspace: "Page Down"', outputs[SWIFT_OUTPUT])
        self.assertEqual(shortcuts["splitDown"]["key"], "-")
        self.assertEqual(shortcuts["nextWorkspace"]["key"], "pagedown")
        self.assertEqual(shortcuts["previousWorkspace"]["key"], "pageup")
        for bad in (
            lambda s: s.pop("closePane"),
            lambda s: s["newPane"].update(key="w"),
            lambda s: s["newPane"].update(key="N"),
            lambda s: s["newPane"].update(key="nn"),
            lambda s: s["splitRight"].update(typed="\\"),
            lambda s: s["newPane"].update(label=" "),
            lambda s: s["newPane"].update(extra=1),
        ):
            changed = copy.deepcopy(SCHEMA["x-clientPolicy"])
            bad(changed["paneShortcuts"])
            with self.assertRaises(ValueError):
                validate(changed, SCHEMA)

    def test_a_debug_build_name_is_the_release_name_and_dev(self):
        names = SCHEMA["x-clientPolicy"]["clientName"]
        self.assertEqual(names["macDev"], "mac-dev")
        for bad in ({"macDev": "mac-debug"}, {"mac": "iphone", "macDev": "iphone-dev"}):
            policy = copy.deepcopy(SCHEMA["x-clientPolicy"])
            policy["clientName"].update(bad)
            with self.subTest(bad=bad), self.assertRaises(ValueError):
                validate(policy, SCHEMA)
        policy = copy.deepcopy(SCHEMA["x-clientPolicy"])
        del policy["clientName"]["desktopDev"]
        with self.assertRaises(ValueError):
            validate(policy, SCHEMA)

    def test_a_client_name_is_a_plain_label_the_engine_can_log(self):
        for bad in ("", "a" * 33, "mac dev", "mac/dev", "mäc", 7):
            policy = copy.deepcopy(SCHEMA["x-clientPolicy"])
            policy["clientName"]["mac"] = bad
            policy["clientName"]["macDev"] = f"{bad}-dev"
            with self.subTest(bad=bad), self.assertRaises(ValueError):
                validate(policy, SCHEMA)

    def test_a_list_of_the_voice_group_has_no_empty_or_padded_entry(self):
        for key in ("continuers", "sentenceAbbreviations", "pictographs", "scriptsWithoutBlanks"):
            for bad in ("a||b", "|a", "a|", " a|b", "a |b", "a|a"):
                changed = copy.deepcopy(SCHEMA["x-clientPolicy"])
                changed["voice"][key] = bad
                with self.subTest(key=key, bad=bad), self.assertRaises(ValueError):
                    validate(changed, SCHEMA)

    def test_the_voice_ranges_are_code_points(self):
        for bad in ("1F000-", "xyz", "1F", "1F000_1FAFF"):
            changed = copy.deepcopy(SCHEMA["x-clientPolicy"])
            changed["voice"]["pictographs"] = bad
            with self.subTest(bad=bad), self.assertRaises(ValueError):
                validate(changed, SCHEMA)

    def test_a_timeout_is_whole_positive_milliseconds(self):
        for value in (0, -5, 1.5, "12"):
            changed = copy.deepcopy(SCHEMA["x-clientPolicy"])
            changed["timeouts"]["requestTimeoutMs"] = value
            with self.assertRaises(ValueError):
                validate(changed, SCHEMA)

    def test_the_web_read_timings_are_shared(self):
        outputs = render_client_policy(SCHEMA, HEADER)
        timings = SCHEMA["x-clientPolicy"]["webRead"]
        self.assertIn(
            f"pub const WEB_READ_SETTLE_POLL_MS: u64 = {timings['settlePollMs']};",
            outputs[RUST_OUTPUT],
        )
        self.assertIn(
            f"static let webReadSettlePollMs = {timings['settlePollMs']}",
            outputs[SWIFT_OUTPUT],
        )
        self.assertIn('"settlePollMs"', outputs[TS_OUTPUT])
        for value in (0, 1.5, "most", True):
            changed = copy.deepcopy(SCHEMA["x-clientPolicy"])
            changed["webRead"]["deadlineShare"] = value
            with self.subTest(value=value), self.assertRaises(ValueError):
                validate(changed, SCHEMA)

    def test_every_usage_provider_has_exactly_one_name(self):
        changed = copy.deepcopy(SCHEMA["x-clientPolicy"])
        del changed["usageProviderNames"]["cursor"]
        with self.assertRaises(ValueError):
            validate(changed, SCHEMA)

    def test_a_harness_rule_names_a_usage_provider_and_is_lower_case_text(self):
        for provider, fragment in (
            ("nobody", "nobody"),
            ("claude", "Claude"),
            ("claude", ""),
            ("claude", "   "),
            ("claude", 7),
        ):
            changed = copy.deepcopy(SCHEMA["x-clientPolicy"])
            changed["usageHarnesses"][provider] = fragment
            with self.subTest(provider=provider, fragment=fragment):
                with self.assertRaises(ValueError):
                    validate(changed, SCHEMA)

    def test_the_harness_rules_are_part_of_the_section(self):
        changed = copy.deepcopy(SCHEMA["x-clientPolicy"])
        del changed["usageHarnesses"]
        with self.assertRaises(ValueError):
            validate(changed, SCHEMA)

    def test_a_page_size_stays_within_the_limit_of_its_request(self):
        for value in (0, 65, "most", 1.5):
            changed = copy.deepcopy(SCHEMA["x-clientPolicy"])
            changed["pageSize"]["queue"] = value
            with self.assertRaises(ValueError):
                validate(changed, SCHEMA)

    def test_the_maximum_is_the_requests_own(self):
        outputs = render_client_policy(SCHEMA, HEADER)
        self.assertIn("pub const PAGE_SIZE_QUEUE: u32 = 64;", outputs[RUST_OUTPUT])
        self.assertIn("static let pageSizeModels: UInt32 = 64", outputs[SWIFT_OUTPUT])
        self.assertNotIn('"maximum"', outputs[TS_OUTPUT])

    def test_every_pane_state_has_a_dot_and_a_running_flag(self):
        missing = copy.deepcopy(SCHEMA["x-clientPolicy"])
        del missing["paneStates"]["dead"]
        with self.assertRaises(ValueError):
            validate(missing, SCHEMA)
        unknown_dot = copy.deepcopy(SCHEMA["x-clientPolicy"])
        unknown_dot["paneStates"]["dead"]["dot"] = "magenta"
        with self.assertRaises(ValueError):
            validate(unknown_dot, SCHEMA)
        outputs = render_client_policy(SCHEMA, HEADER)
        self.assertIn("pub fn is_turn_running(&self) -> bool", outputs[RUST_OUTPUT])
        self.assertIn("public var isTurnRunning: Bool", outputs[SWIFT_OUTPUT])

    def test_a_cap_is_a_positive_whole_number_and_is_a_usize_in_rust(self):
        for value in (0, -1, 1.5, "128"):
            changed = copy.deepcopy(SCHEMA["x-clientPolicy"])
            changed["caps"]["webLinks"] = value
            with self.assertRaises(ValueError):
                validate(changed, SCHEMA)
        outputs = render_client_policy(SCHEMA, HEADER)
        self.assertIn("pub const CAPS_WEB_LINKS: usize = 128;", outputs[RUST_OUTPUT])
        self.assertIn("static let capsModelPages = 32", outputs[SWIFT_OUTPUT])

    def test_the_inline_image_types_are_distinct_media_types(self):
        for types in ([], ["image/png", "image/png"], ["png"]):
            changed = copy.deepcopy(SCHEMA["x-clientPolicy"])
            changed["inlineImageTypes"] = types
            with self.assertRaises(ValueError):
                validate(changed, SCHEMA)

    def test_the_roles_are_closed(self):
        extra = copy.deepcopy(SCHEMA["x-clientPolicy"])
        extra["configRoles"]["verbosity"] = {"category": "verbosity"}
        with self.assertRaises(ValueError):
            validate(extra, SCHEMA)
        unknown_field = copy.deepcopy(SCHEMA["x-clientPolicy"])
        unknown_field["configRoles"]["model"]["alias"] = "m"
        with self.assertRaises(ValueError):
            validate(unknown_field, SCHEMA)

    def test_the_response_attachments_cap_holds_the_largest_attachment_an_answer_carries(self):
        held = SCHEMA["x-clientPolicy"]["responseAttachments"]["bytes"]
        limits = SCHEMA["x-limits"]
        # An answer's attachment: a writing image, a web screenshot, a range of a package.
        for name in ("writingImageBytes", "webScreenshotBytes", "attachmentPayloadBytes"):
            with self.subTest(name=name):
                self.assertGreaterEqual(held, limits[name])

    def test_a_viewed_rendered_view_is_read_again_before_the_engine_stops_following_it(self):
        beat_ms = SCHEMA["x-clientPolicy"]["timeouts"]["renderedViewKeepAliveMs"]
        watch_ms = SCHEMA["x-limits"]["renderedViewWatchSec"] * 1000
        self.assertLess(beat_ms, watch_ms)


if __name__ == "__main__":
    unittest.main()
