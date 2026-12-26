"""Regression tests for the dead public function check."""

from __future__ import annotations

import tempfile
import unittest
from pathlib import Path

from check_dead_pub import candidates, problems

LIBRARY = '''
pub fn used() {}
pub fn dead() {}
pub async fn dead_async() {}
pub const fn dead_const() {}
pub fn only_tests_call_me() {}
pub fn only_a_comment_names_me() {}
pub fn only_a_string_names_me() {}
pub fn called_from_desktop() {}
pub fn serialize() {}
pub(crate) fn crate_private() {}
fn private() {}
// only_a_comment_names_me
const NAME: &str = "only_a_string_names_me";

pub fn caller() {
    used();
}

#[cfg(test)]
mod tests {
    pub fn defined_in_tests() {}
    fn t() {
        only_tests_call_me();
    }
}

#[cfg(all(test, feature = "test-support"))]
fn also_test_only() {
    only_tests_call_me();
}

struct Probe {
    #[cfg(test)]
    counter: u32,
}

fn after_a_cfg_test_field() {
    called_later();
}
'''


class DeadPubTests(unittest.TestCase):
    def fixture(self) -> Path:
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        root = Path(directory.name)
        for relative in ("engine/crate/src", "engine/crate/tests", "apps/desktop/src"):
            (root / relative).mkdir(parents=True)
        (root / "engine/crate/src/lib.rs").write_text(LIBRARY)
        (root / "engine/crate/src/testing.rs").write_text("pub fn test_helper() {}\n")
        (root / "engine/crate/tests/it.rs").write_text("fn t() { dead(); pub fn x() {} }\n")
        (root / "apps/desktop/src/main.rs").write_text("fn main() { called_from_desktop(); }\n")
        return root

    def test_a_module_file_only_tests_compile_neither_defines_nor_references_a_name(self):
        root = self.fixture()
        source = root / "engine/crate/src"
        (source / "hooks").mkdir()
        (source / "lib.rs").write_text(
            "#[cfg(test)]\nmod store_tests;\n"
            "#[cfg(feature = \"test-hooks\")]\npub mod hooks;\n"
            "#[cfg(any(test, feature = \"test-support\"))]\npub(crate) mod interfered;\n"
            "#[cfg(feature = \"tokio\")]\npub mod waiting;\n"
            "pub fn only_tests_call_me() {}\npub fn only_hooks_call_me() {}\n"
        )
        (source / "store_tests.rs").write_text("pub fn a() { only_tests_call_me(); }\n")
        (source / "hooks.rs").write_text("mod peers;\npub fn b() { only_hooks_call_me(); }\n")
        (source / "hooks/peers.rs").write_text("pub fn c() {}\n")
        (source / "interfered.rs").write_text("pub fn d() {}\n")
        # Another feature is part of a product build.
        (source / "waiting.rs").write_text("pub fn wait_for_it() {}\n")
        self.assertEqual(
            [name for _, _, name in candidates(root)],
            ["only_tests_call_me", "only_hooks_call_me", "wait_for_it"],
        )

    def test_an_item_behind_a_test_feature_is_test_code_and_what_follows_it_is_not(self):
        root = self.fixture()
        (root / "engine/crate/src/lib.rs").write_text(
            "#[cfg(feature = \"test-support\")]\npub mod slow_disk {\n    pub fn hold() {}\n}\n"
            "#[cfg(test)]\nmod tests {\n    #[cfg(feature = \"test-hooks\")]\n    fn t() {}\n}\n"
            "pub fn dead() {}\n"
            "// #[cfg(feature = \"test-hooks\")]\npub fn dead_too() {}\n"
            "#[cfg(test)]\n#[cfg(feature = \"test-hooks\")]\nfn both() {}\n"
            "pub fn dead_after_both() {}\n"
            "#[cfg(not(feature = \"test-hooks\"))]\npub fn dead_in_the_product() {}\n"
        )
        self.assertEqual(
            [name for _, _, name in candidates(root)],
            ["dead", "dead_too", "dead_after_both", "dead_in_the_product"],
        )

    def test_lists_only_pub_fns_no_production_code_references(self):
        names = [name for _, _, name in candidates(self.fixture())]
        self.assertEqual(
            names,
            [
                "dead",
                "dead_async",
                "dead_const",
                "only_tests_call_me",
                "only_a_comment_names_me",
                "only_a_string_names_me",
                "caller",
            ],
        )

    def test_a_pub_fn_of_the_desktop_that_only_tests_call_is_listed(self):
        root = self.fixture()
        crate = root / "apps/desktop/crates/client/src"
        crate.mkdir(parents=True)
        (crate / "lib.rs").write_text(
            "pub fn used_by_the_window() {}\n"
            "pub fn desktop_dead() {}\n"
            "pub fn caller() { used_by_the_window(); }\n"
            "#[cfg(test)]\nmod tests { fn t() { super::desktop_dead(); } }\n"
        )
        found = [(path, name) for path, _, name in candidates(root) if "apps/desktop" in path]
        self.assertEqual(
            found,
            [
                ("apps/desktop/crates/client/src/lib.rs", "desktop_dead"),
                ("apps/desktop/crates/client/src/lib.rs", "caller"),
            ],
        )

    def test_a_method_the_kotlin_app_calls_in_lower_camel_case_is_used(self):
        root = self.fixture()
        crate = root / "apps/android/core/src"
        crate.mkdir(parents=True)
        (crate / "lib.rs").write_text("pub fn send_prompt() {}\npub fn forgotten_method() {}\n")
        app = root / "apps/android/app/src/main/kotlin/app"
        app.mkdir(parents=True)
        (app / "Model.kt").write_text("fun send(core: Core) = core.sendPrompt()\n")
        found = [name for path, _, name in candidates(root) if "apps/android" in path]
        self.assertEqual(found, ["forgotten_method"])

    def test_a_dead_function_elsewhere_is_still_listed_when_a_kotlin_file_has_its_name(self):
        root = self.fixture()
        crate = root / "apps/desktop/crates/client/src"
        crate.mkdir(parents=True)
        (crate / "lib.rs").write_text("pub fn send_prompt() {}\n")
        engine = root / "engine/crate/src"
        (engine / "extra.rs").write_text("pub fn open_pane() {}\n")
        app = root / "apps/android/app/src/main/kotlin/app"
        app.mkdir(parents=True)
        (app / "Model.kt").write_text("fun send(core: Core) { core.sendPrompt(); core.openPane() }\n")
        found = {name for _, _, name in candidates(root)}
        self.assertLessEqual({"send_prompt", "open_pane"}, found)

    def test_reports_the_line_of_the_definition(self):
        found = {name: line for _, line, name in candidates(self.fixture())}
        self.assertEqual(found["dead"], 3)

    def test_a_test_item_after_a_cfg_test_field_does_not_hide_production_code(self):
        root = self.fixture()
        (root / "engine/crate/src/lib.rs").write_text(
            "pub fn called_later() {}\n"
            "struct Probe {\n    #[cfg(test)]\n    counter: u32,\n}\n"
            "fn caller() { called_later(); }\n"
        )
        self.assertEqual(candidates(root), [])

    def test_generated_code_counts_as_a_reference(self):
        root = self.fixture()
        (root / "engine/crate/src/generated.rs").write_text("fn g() { dead(); }\n")
        names = [name for _, _, name in candidates(root)]
        self.assertNotIn("dead", names)

    def test_the_allowlist_keeps_a_reviewed_entry_and_rejects_stale_ones(self):
        root = self.fixture()
        everything = {
            f"engine/crate/src/lib.rs::{name}": "reason"
            for _, _, name in candidates(root)
        }
        self.assertEqual(problems(root, everything), [])
        stale = {**everything, "engine/crate/src/lib.rs::gone": "reason"}
        self.assertEqual(
            problems(root, stale),
            ["engine/crate/src/lib.rs::gone: allowlist entry matches no dead pub fn; remove it"],
        )
        blank = {**everything, "engine/crate/src/lib.rs::dead": " "}
        self.assertEqual(
            problems(root, blank),
            ["engine/crate/src/lib.rs::dead: allowlist entry needs a reason"],
        )

    def test_an_unlisted_candidate_names_the_fix(self):
        messages = problems(self.fixture(), {})
        self.assertEqual(len(messages), 7)
        self.assertTrue(messages[0].startswith("engine/crate/src/lib.rs:3: pub fn dead "))

    def test_the_repository_has_no_dead_pub_fn(self):
        from check_dead_pub import ALLOWLIST
        from dead_declarations import ROOT
        import json

        allowlist = json.loads(ALLOWLIST.read_text(encoding="utf-8"))
        self.assertEqual(problems(ROOT, allowlist), [])


if __name__ == "__main__":
    unittest.main()
