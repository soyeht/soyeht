"""Regression tests for the versioned Q1 quality ratchet."""

from __future__ import annotations

import copy
import json
import os
import shutil
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

from quality_core import (
    DUPLICATION_SCANS,
    JUSTIFICATIONS_NAME,
    MEASUREMENT_VERSION,
    PANIC_KEY,
    SWALLOWED_KEY,
    QualityError,
    baseline_from_measurement,
    baseline_relaxations,
    duplicate_measurement,
    differences,
    engine_production_panics,
    measure,
    periphery_status,
    scan_timeout,
    head_commit,
    read_measured,
    source_measurements,
    tool_paths,
    unjustified_relaxations,
)
from check_quality import (
    CENTRAL_OBJECT_KEY,
    central_object_changes,
    central_object_counts,
    measure_with_central_objects,
    unjustified_central_objects,
)
from review_report import render


ROOT = Path(__file__).resolve().parents[1]
REPEATED_RUST = (
    "pub fn calculation(value: usize) -> usize {\n"
    "    let first = value + 11;\n"
    "    let second = first * 2;\n"
    "    let third = second + first;\n"
    "    let fourth = third / 3;\n"
    "    let fifth = fourth + second;\n"
    "    let sixth = fifth + third;\n"
    "    sixth + fourth\n"
    "}\n"
)
CORE_FIXTURE = (
    "pub struct Core {\n"
    "    pub store: Store,\n"
    "    pub(crate) reads: Reads,\n"
    "    pub(super) clock: Arc<dyn Clock>,\n"
    "    private: u8,\n"
    "    nested: Nested,\n"
    "}\n\n"
    "pub struct Nested {\n"
    "    pub escaped: u8,\n"
    "}\n"
)
CENTRAL_ZEROES = {key: 0 for key in (
    "core_impl_files", "core_open_fields", "engine_client_extension_files", "workbench_impl_files")}


def git(root: Path, *arguments: str) -> None:
    subprocess.run(
        [
            "git",
            "-c",
            "user.name=Gate Test",
            "-c",
            "user.email=gate@example.invalid",
            "-c",
            "commit.gpgsign=false",
            *arguments,
        ],
        cwd=root,
        check=True,
        capture_output=True,
    )


def publish_as_origin_main(root: Path) -> None:
    """Commit the tree and point origin/main at it, as a merged main would."""
    if not (root / ".git").exists():
        git(root, "init", "--quiet")
    git(root, "add", "--all")
    git(root, "commit", "--quiet", "--allow-empty", "--message", "Base")
    git(root, "update-ref", "refs/remotes/origin/main", "HEAD")


def empty_measurement() -> dict:
    return {
        "version": MEASUREMENT_VERSION,
        PANIC_KEY: 0,
        SWALLOWED_KEY: dict.fromkeys(
            ("swift_try_optional", "rust_ok", "rust_let_underscore", "rust_err_wildcard"), 0
        ),
        "duplication": {
            area: {"clones": 0, "duplicated_lines": 0, "percent": 0}
            for area in DUPLICATION_SCANS
        },
        "oversized_files": {},
        "loose_literals": {},
    }


class QualityRatchetTests(unittest.TestCase):
    def test_a_clone_increase_is_a_relaxation_and_a_decrease_an_improvement(self):
        baseline = empty_measurement()
        actual = copy.deepcopy(baseline)
        actual["duplication"]["engine"]["clones"] = 1
        self.assertEqual(differences(baseline, actual)[0][0], "RELAXATION")
        self.assertEqual(differences(actual, baseline)[0][0], "IMPROVEMENT")

    def test_an_area_the_older_baseline_did_not_scan_has_nothing_to_compare(self):
        after = empty_measurement()
        before = copy.deepcopy(after)
        del before["duplication"]["desktop"]
        after["duplication"]["desktop"]["clones"] = 3
        self.assertEqual(baseline_relaxations(before, after), [])

    def test_a_swallowed_error_metric_the_older_baseline_did_not_count_has_nothing_to_compare(self):
        after = empty_measurement()
        before = copy.deepcopy(after)
        del before[SWALLOWED_KEY]["rust_err_wildcard"]
        after[SWALLOWED_KEY]["rust_err_wildcard"] = 34
        self.assertEqual(baseline_relaxations(before, after), [])
        # A metric the older baseline did count still cannot grow.
        before[SWALLOWED_KEY]["rust_ok"] = 1
        after[SWALLOWED_KEY]["rust_ok"] = 2
        self.assertEqual([change.key for change in baseline_relaxations(before, after)], ["swallowed_errors.rust_ok"])

    def test_percentage_is_informational_not_in_the_baseline(self):
        measured = empty_measurement()
        baseline = baseline_from_measurement(measured)
        self.assertNotIn("percent", baseline["duplication"]["engine"])
        measured["duplication"]["engine"]["percent"] = 1.23
        self.assertEqual(differences(baseline, measured), [])

    def test_literal_trade_between_files_is_red(self):
        baseline = empty_measurement()
        old_file = "apps/mac/Sources/Old.swift"
        new_file = "apps/mac/Sources/AppRail.swift"
        baseline["loose_literals"][old_file] = {"padding": 1}
        actual = copy.deepcopy(baseline)
        actual["loose_literals"] = {new_file: {"padding": 1}}
        changes = differences(baseline, actual)
        self.assertEqual([change.direction for change in changes], ["RELAXATION", "IMPROVEMENT"])

    def test_existing_file_cap_cannot_grow_and_must_follow_shrinking_file(self):
        baseline = empty_measurement()
        baseline["oversized_files"]["engine/example.rs"] = 900
        actual = copy.deepcopy(baseline)
        actual["oversized_files"]["engine/example.rs"] = 901
        self.assertEqual(differences(baseline, actual)[0][0], "RELAXATION")
        actual["oversized_files"]["engine/example.rs"] = 850
        self.assertEqual(differences(baseline, actual)[0][0], "IMPROVEMENT")
        actual["oversized_files"].clear()
        self.assertEqual(differences(baseline, actual)[0][0], "IMPROVEMENT")

    def test_new_oversized_file_and_loose_literal_fail(self):
        baseline = empty_measurement()
        actual = copy.deepcopy(baseline)
        actual["oversized_files"]["apps/mac/Sources/New.swift"] = 801
        actual["loose_literals"]["apps/mac/Sources/New.swift"] = {"padding": 1}
        self.assertEqual([change.direction for change in differences(baseline, actual)], ["RELAXATION", "RELAXATION"])

    def test_any_engine_production_panic_fails_whatever_the_baseline_says(self):
        baseline = empty_measurement()
        actual = copy.deepcopy(baseline)
        actual[PANIC_KEY] = 1
        (change,) = differences(baseline, actual)
        self.assertEqual((change.direction, change.key), ("RELAXATION", PANIC_KEY))
        baseline[PANIC_KEY] = 5  # an edited baseline cannot buy headroom
        self.assertEqual([c.key for c in differences(baseline, actual)], [PANIC_KEY])
        reason = {PANIC_KEY: {"value": 1, "reason": "no reason is enough"}}
        self.assertEqual([c.key for c in unjustified_relaxations(empty_measurement(), actual, reason)], [PANIC_KEY])
        actual[PANIC_KEY] = 0
        self.assertEqual(differences(baseline, actual), [])

    def test_engine_panics_skip_test_items_tests_dirs_and_generated_code(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            source = root / "engine/demo/src"
            source.mkdir(parents=True)
            (source / "lib.rs").write_text(
                "fn live(v: Option<u8>) -> u8 { v.unwrap() }\n"
                "fn loud() { panic!(\"stop\") }\n"
                "// value.expect(\"in a comment\")\n"
                "#[cfg(test)]\nmod tests { fn t() { None::<u8>.unwrap(); } }\n"
                "#[cfg(all(test, target_os = \"macos\"))]\n"
                "mod mac_tests { fn t() { None::<u8>.unwrap(); } }\n"
            )
            (source / "generated.rs").write_text("fn g() { None::<u8>.unwrap(); }\n")
            for directory_name in ("tests", "benches"):
                extra = root / "engine/demo" / directory_name
                extra.mkdir()
                (extra / "it.rs").write_text("fn t() { None::<u8>.expect(\"x\"); }\n")
            self.assertEqual(engine_production_panics(root), 2)

    def test_desktop_production_code_counts_toward_the_same_panic_ceiling(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            source = root / "apps/desktop/crates/demo/src"
            source.mkdir(parents=True)
            (source / "lib.rs").write_text(
                "pub fn live(v: Option<u8>) -> u8 { v.unwrap() }\n"
                "#[cfg(test)]\nmod tests { fn t() { None::<u8>.unwrap(); } }\n"
            )
            tests = root / "apps/desktop/crates/demo/tests"
            tests.mkdir()
            (tests / "it.rs").write_text("fn t() { None::<u8>.expect(\"x\"); }\n")
            self.assertEqual(engine_production_panics(root), 1)

    def test_engine_panics_skip_test_modules_in_their_own_files(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            source = root / "engine/demo/src"
            (source / "push").mkdir(parents=True)
            (source / "lib.rs").write_text(
                "mod push;\nmod live;\n#[cfg(test)]\nmod foo;\n"
                "#[cfg(all(test, target_os = \"macos\"))]\npub(crate) mod mac_fixture;\n"
                "pub fn after_declaration(v: Option<u8>) -> u8 { v.expect(\"counted\") }\n"
            )
            (source / "foo.rs").write_text(
                "mod helpers;\nfn t() { None::<u8>.unwrap(); }\n"
            )
            (source / "foo").mkdir()
            (source / "foo/helpers.rs").write_text("fn h() { panic!(\"test only\") }\n")
            (source / "mac_fixture.rs").write_text("fn f() { None::<u8>.unwrap(); }\n")
            (source / "push/mod.rs").write_text("#[cfg(test)]\nmod tests;\n")
            (source / "push/tests.rs").write_text("fn t() { None::<u8>.unwrap(); }\n")
            (source / "live.rs").write_text("pub fn live(v: Option<u8>) -> u8 { v.unwrap() }\n")
            self.assertEqual(engine_production_panics(root), 2)

    def test_raising_a_baseline_entry_needs_a_reason_for_that_value(self):
        previous = empty_measurement()
        raised = copy.deepcopy(previous)
        raised["oversized_files"]["engine/big.rs"] = 900
        key = "oversized_files.engine/big.rs"
        self.assertEqual([change.key for change in unjustified_relaxations(previous, raised, {})], [key])
        stale = {key: {"value": 850, "reason": "an older, smaller raise"}}
        self.assertEqual(len(unjustified_relaxations(previous, raised, stale)), 1)
        blank = {key: {"value": 900, "reason": "  "}}
        self.assertEqual(len(unjustified_relaxations(previous, raised, blank)), 1)
        written = {key: {"value": 900, "reason": "generated table split next"}}
        self.assertEqual(unjustified_relaxations(previous, raised, written), [])
        # Lowering an entry never needs a reason, and a missing base checks nothing.
        self.assertEqual(unjustified_relaxations(raised, previous, {}), [])
        self.assertEqual(unjustified_relaxations(None, raised, {}), [])

    def test_report_marks_every_baseline_relaxation_red(self):
        before = empty_measurement()
        before["oversized_files"]["engine/existing.rs"] = 900
        after = copy.deepcopy(before)
        after["duplication"]["engine"]["clones"] = 1
        after["oversized_files"]["engine/existing.rs"] = 901
        after["oversized_files"]["engine/new.rs"] = 810
        after["loose_literals"]["apps/mac/Sources/New.swift"] = {"font_name": 1}
        reasons = {"oversized_files.engine/new.rs": {"value": 810, "reason": "split in #999"}}
        report = render(before, after, after, "main", "SKIPPED (not installed)", None, reasons)
        self.assertEqual(report.count("🔴 "), 5)  # heading plus four loosened entries
        self.assertIn("written justification required", report)
        self.assertIn("engine/new.rs: cap 800, actual 810; split the file — justification: split in #999", report)
        self.assertEqual(report.count("MISSING justification"), 3)

    def test_report_marks_a_central_object_relaxation_red_with_its_reason(self):
        before = empty_measurement()
        before[CENTRAL_OBJECT_KEY] = dict(CENTRAL_ZEROES)
        after = copy.deepcopy(before)
        after[CENTRAL_OBJECT_KEY]["core_impl_files"] = 1
        reasons = {f"{CENTRAL_OBJECT_KEY}.core_impl_files": {"value": 1, "reason": "split next"}}
        report = render(before, after, after, "main", "SKIPPED", before, reasons)
        self.assertIn("central object core_impl_files: baseline 0, actual 1", report)
        self.assertIn("justification: split next", report)
        self.assertIn("MISSING justification", render(before, after, after, "main", "SKIPPED", before))

    def test_the_report_measures_central_objects_as_the_check_does(self):
        with patch("check_quality.measure", return_value=empty_measurement()):
            current = measure_with_central_objects(ROOT, Path("jscpd"), "machete")
        self.assertEqual(current[CENTRAL_OBJECT_KEY], central_object_counts(ROOT))

    def test_missing_jscpd_has_install_command(self):
        with tempfile.TemporaryDirectory() as directory:
            with self.assertRaisesRegex(
                QualityError, r"npm ci --prefix scripts/quality"
            ):
                tool_paths(Path(directory))

    def test_missing_jscpd_is_restored_from_the_lockfile_without_network(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            tools = root / "scripts/quality"
            tools.mkdir(parents=True)
            for name in ("package.json", "package-lock.json"):
                shutil.copy(ROOT / "scripts/quality" / name, tools / name)
            jscpd, _ = tool_paths(root)
            self.assertTrue(jscpd.is_file())

    def test_missing_machete_is_red_and_missing_periphery_is_skipped(self):
        with tempfile.TemporaryDirectory() as empty_cargo_home:
            with (
                patch("quality_core.shutil.which", return_value=None),
                patch.dict(os.environ, {"CARGO_HOME": empty_cargo_home}),
            ):
                with self.assertRaisesRegex(
                    QualityError, r"cargo install cargo-machete --version"
                ):
                    tool_paths(ROOT)
                self.assertIn("SKIPPED", periphery_status(ROOT))

    def test_scan_deadline_grows_with_the_load_per_core_up_to_a_ceiling(self):
        self.assertEqual(scan_timeout(load=0.5, cores=8, environment={}), 300)
        self.assertEqual(scan_timeout(load=8, cores=8, environment={}), 300)
        self.assertEqual(scan_timeout(load=24, cores=8, environment={}), 900)
        self.assertEqual(scan_timeout(load=110, cores=8, environment={}), 1800)

    def test_scan_deadline_can_be_set_and_rejects_nonsense(self):
        environment = {"SOYEHT_SCAN_TIMEOUT": "42"}
        self.assertEqual(scan_timeout(load=500, cores=1, environment=environment), 42)
        for bad in ("0", "-5", "soon"):
            with self.assertRaises(QualityError):
                scan_timeout(environment={"SOYEHT_SCAN_TIMEOUT": bad})

    def test_a_hung_scanner_still_fails_at_the_deadline(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            source = root / "engine/crate/src"
            source.mkdir(parents=True)
            (source / "lib.rs").write_text("fn main() {}\n")
            hung = root / "jscpd"
            hung.write_text("#!/bin/sh\nsleep 30\n")
            hung.chmod(0o755)
            with patch.dict(os.environ, {"SOYEHT_SCAN_TIMEOUT": "1"}):
                with self.assertRaisesRegex(QualityError, r"jscpd exceeded 1 s for engine"):
                    duplicate_measurement(root, "engine", hung)

    def test_real_clone_is_detected_in_disposable_sources(self):
        jscpd, _ = tool_paths(ROOT)
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            source = root / "engine/crate/src"
            source.mkdir(parents=True)
            (source / "one.rs").write_text(REPEATED_RUST)
            (source / "two.rs").write_text(REPEATED_RUST)
            actual = duplicate_measurement(root, "engine", jscpd)
        self.assertGreater(actual["clones"], 0)

    def test_the_desktop_views_scan_finds_a_clone_the_default_size_misses(self):
        jscpd, _ = tool_paths(ROOT)
        short = (
            "fn chip(label: &str) -> usize {\n"
            "    let first = label.len() + 11;\n"
            "    let second = first * 2 + label.len();\n"
            "    second + first\n"
            "}\n"
        )
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            source = root / "apps/desktop/crates/soyeht-desktop/src"
            source.mkdir(parents=True)
            (source / "one.rs").write_text(short)
            (source / "two.rs").write_text(short)
            views = duplicate_measurement(root, "desktop_views", jscpd)
            default = duplicate_measurement(root, "desktop", jscpd)
        self.assertGreater(views["clones"], 0)
        self.assertEqual(default["clones"], 0)

    def test_the_python_scan_counts_a_body_repeated_in_two_scripts(self):
        jscpd, _ = tool_paths(ROOT)
        body = "def run(values):\n" + "".join(
            f"    value_{i} = values[{i}] + {i} * 2\n" for i in range(12)
        )
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            scripts = root / "scripts"
            scripts.mkdir()
            (scripts / "one.py").write_text(body)
            (scripts / "two.py").write_text(body)
            # `contracts` is absent: a folder the checkout lacks does not fail the scan.
            actual = duplicate_measurement(root, "python", jscpd)
        self.assertEqual(actual["clones"], 1)

    def test_disposable_file_at_801_lines_is_reported(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            source = root / "apps/mac/Sources"
            source.mkdir(parents=True)
            (source / "Inflated.swift").write_text("let value = 1\n" * 801)
            oversized, _ = source_measurements(root)
        self.assertEqual(oversized["apps/mac/Sources/Inflated.swift"], 801)

    def test_python_files_of_scripts_and_contracts_share_the_file_limit(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            for name, lines in (
                ("scripts/big.py", 801),
                ("scripts/test_big.py", 900),  # tests count, as in the other languages
                ("scripts/exact.py", 800),
                ("contracts/big.py", 850),
                ("scripts/quality/node_modules/pkg/vendored.py", 2000),
                ("apps/tool/elsewhere.py", 2000),  # only scripts/ and contracts/ are measured
            ):
                path = root / name
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_text("value = 1\n" * lines)
            oversized, _ = source_measurements(root)
        self.assertEqual(
            oversized,
            {"scripts/big.py": 801, "scripts/test_big.py": 900, "contracts/big.py": 850},
        )

    def test_only_a_generated_header_on_the_first_line_exempts_a_file_from_the_limit(self):
        for folder, suffix, mark in (("engine/a/src", ".rs", "//"), ("apps/mac/Sources", ".swift", "//"),
                                     ("apps/android/app/src", ".kt", "//"), ("scripts", ".py", "#")):
            header = f"{mark} Generated from contracts/protocol.json. Do not edit.\n"
            with self.subTest(suffix=suffix), tempfile.TemporaryDirectory() as directory:
                (Path(directory) / folder).mkdir(parents=True)
                for name, start in (("output", header), ("by_hand", ""), ("late", "\n" + header), ("other", f"{mark} Generated by hand\n")):
                    (Path(directory) / folder / (name + suffix)).write_text(start + "x\n" * 900)
                self.assertEqual(source_measurements(Path(directory))[0], {
                    f"{folder}/{name}{suffix}": lines for name, lines in (("by_hand", 900), ("late", 902), ("other", 901))})

    def test_python_file_cap_may_not_grow_and_a_new_file_may_not_pass_the_limit(self):
        baseline = empty_measurement()
        baseline["oversized_files"]["scripts/old.py"] = 900
        actual = copy.deepcopy(baseline)
        self.assertEqual(differences(baseline, actual), [])
        actual["oversized_files"]["scripts/old.py"] = 901
        grown = differences(baseline, actual)
        self.assertEqual([c.direction for c in grown], ["RELAXATION"])
        self.assertIn("split the file", grown[0].message)
        actual["oversized_files"]["scripts/old.py"] = 850
        self.assertEqual([c.direction for c in differences(baseline, actual)], ["IMPROVEMENT"])
        actual["oversized_files"] = {"contracts/new.py": 801}
        changes = {c.key: c.direction for c in differences(baseline, actual)}
        self.assertEqual(
            changes,
            {"oversized_files.contracts/new.py": "RELAXATION", "oversized_files.scripts/old.py": "IMPROVEMENT"},
        )

    def test_literal_patterns_find_direct_values_but_exempt_limits(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            swift = root / "apps/mac/Sources/Control.swift"
            swift.parent.mkdir(parents=True)
            swift.write_text(
                ".padding(.horizontal, 8)\n"
                "RoundedRectangle(cornerRadius: 10)\n"
                ".font(.system(size: 14))\n"
                '.font(.custom("Another Font", size: 14))\n'
            )
            rust = root / "engine/crate/src/mod.rs"
            rust.parent.mkdir(parents=True)
            rust.write_text("const BUFFER: usize = 4096;\n")
            (rust.parent / "limits.rs").write_text("const BUFFER: usize = 512;\n")
            _, literals = source_measurements(root)
        self.assertEqual(
            literals["apps/mac/Sources/Control.swift"],
            {
                "padding": 1,
                "corner_radius": 1,
                "system_font_size": 1,
                "font_name": 1,
            },
        )
        self.assertEqual(literals["engine/crate/src/mod.rs"]["rust_limits"], 1)

    def test_central_objects_count_inherent_impls_once_and_skip_tests_and_trait_impls(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            core = root / "engine/soyeht-engine/src"
            core.mkdir(parents=True)
            (core / "core.rs").write_text(CORE_FIXTURE)
            (core / "one.rs").write_text("impl Core {\n}\n")
            (core / "two.rs").write_text("impl Core {\n}\n\nimpl Core {\n}\n")
            (core / "generic.rs").write_text("impl<T> Core<T> {\n}\n")
            (core / "qualified.rs").write_text("impl crate::core::Core {\n}\n")
            (core / "nested.rs").write_text("impl<T: Into<String>> Core {\n}\n")
            (core / "trait.rs").write_text("impl Display for Core {\n}\n\nimpl Display for crate::core::Core {\n}\n")
            (core / "tests.rs").write_text("impl Core {\n}\n")
            (core / "lib.rs").write_text("#[cfg(test)]\nmod x_tests;\n")
            (core / "x_tests.rs").write_text("impl Core {\n}\n")
            (core / "inline.rs").write_text("#[cfg(test)]\nmod fixture {\n    impl Core {\n    }\n}\n")
            (core / "tests").mkdir()
            (core / "tests/more.rs").write_text("impl Core {\n}\n")
            desktop = root / "apps/desktop/crates/soyeht-desktop/src"
            desktop.mkdir(parents=True)
            (desktop / "flow.rs").write_text("impl Workbench {\n}\n")
            (desktop / "qualified.rs").write_text("impl crate::app::Workbench {\n}\n")
            (desktop / "trait.rs").write_text("impl Display for Workbench {\n}\n")
            shared = root / "apps/shared/Sources/SoyehtClient"
            shared.mkdir(parents=True)
            (shared / "One.swift").write_text(
                "extension EngineClient {\n}\n\nextension EngineClient {\n}\n"
            )
            (shared / "Stub.swift").write_text("struct EngineClientStub {}\n")
            tests = root / "apps/shared/Tests/SoyehtClientTests"
            tests.mkdir(parents=True)
            (tests / "Test.swift").write_text("extension EngineClient {\n}\n")
            self.assertEqual(
                central_object_counts(root),
                {
                    "core_impl_files": 5,
                    "core_open_fields": 3,
                    "engine_client_extension_files": 1,
                    "workbench_impl_files": 2,
                },
            )

    def test_a_central_object_count_may_not_grow_and_a_drop_lowers_the_baseline(self):
        baseline = {CENTRAL_OBJECT_KEY: dict(CENTRAL_ZEROES)}
        actual = copy.deepcopy(baseline)
        self.assertEqual(central_object_changes(baseline, actual), [])
        actual[CENTRAL_OBJECT_KEY]["core_impl_files"] = 1
        (grown,) = central_object_changes(baseline, actual)
        self.assertEqual(grown.direction, "RELAXATION")
        self.assertIn("move new state into a domain struct", grown.message)
        actual[CENTRAL_OBJECT_KEY]["core_impl_files"] = 0
        baseline[CENTRAL_OBJECT_KEY]["core_impl_files"] = 1
        (dropped,) = central_object_changes(baseline, actual)
        self.assertEqual(dropped.direction, "IMPROVEMENT")

    def test_a_central_object_raise_needs_a_reason_and_an_older_baseline_has_none(self):
        previous = {CENTRAL_OBJECT_KEY: dict(CENTRAL_ZEROES)}
        raised = copy.deepcopy(previous)
        raised[CENTRAL_OBJECT_KEY]["core_open_fields"] = 45
        reason = {f"{CENTRAL_OBJECT_KEY}.core_open_fields": {"value": 45, "reason": "split next"}}
        self.assertEqual(
            [change.key for change in unjustified_central_objects(previous, raised, {})],
            [f"{CENTRAL_OBJECT_KEY}.core_open_fields"],
        )
        self.assertEqual(unjustified_central_objects(previous, raised, reason), [])
        # A baseline written before this section existed has nothing to compare.
        self.assertEqual(unjustified_central_objects({}, raised, {}), [])
        self.assertEqual(unjustified_central_objects(None, raised, {}), [])

    def test_full_gate_fails_regressions(self):
        jscpd, machete = tool_paths(ROOT)
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            fixture = GateFixture(root, jscpd, machete)
            crate, mac_item, rail = fixture.crate, fixture.mac_item, fixture.rail
            self.assertEqual(fixture.gate().returncode, 0)
            clone = crate / "src/clone.rs"
            clone.write_text(REPEATED_RUST)
            clone_result = fixture.gate()
            self.assertEqual(clone_result.returncode, 1)
            self.assertIn("duplication engine.clones", clone_result.stderr)
            print(first_line_with(clone_result.stderr, "duplication engine.clones"))
            clone.unlink()
            mac_item.write_text("let value = 1\n" * 801)
            inflated_result = fixture.gate()
            self.assertEqual(inflated_result.returncode, 1)
            self.assertIn(
                "file apps/mac/Sources/Item.swift: cap 800, actual 801",
                inflated_result.stderr,
            )
            print(
                first_line_with(
                    inflated_result.stderr, "file apps/mac/Sources/Item.swift"
                )
            )
            mac_item.write_text(
                MAC_ITEM.replace(".padding(12)", ".padding(MacTheme.Space.small)")
            )
            rail.write_text(RAIL + ".padding(8)\n")
            traded = fixture.gate()
            self.assertEqual(traded.returncode, 1)
            self.assertIn(
                "literal apps/mac/Sources/AppRail.swift padding", traded.stderr
            )
            print(
                first_line_with(
                    traded.stderr, "literal apps/mac/Sources/AppRail.swift padding"
                )
            )
            mac_item.write_text(MAC_ITEM)
            rail.write_text(RAIL)
            unique = root / "apps/mac/Sources/Unique.swift"
            unique.write_text(
                "struct TurquoiseOrbit {\n"
                '  let nebula = "distant cloud"\n'
                '  let compass = "northern route"\n'
                '  let harbor = "quiet landing"\n'
                '  let lantern = "winter beacon"\n'
                "}\n"
            )
            self.assertEqual(fixture.gate().returncode, 0)

            # A new unwrap in engine production code cannot pass.
            risky = crate / "src/risky.rs"
            risky.write_text("pub fn risky(v: Option<u8>) -> u8 {\n    v.unwrap()\n}\n")
            panicked = fixture.gate()
            self.assertEqual(panicked.returncode, 1)
            self.assertIn(
                "REGRESSION: engine production unwrap/expect/panic!: allowed 0, actual 1",
                panicked.stderr,
            )
            risky.unlink()
            self.assertEqual(fixture.gate().returncode, 0)

    def test_full_gate_needs_exact_baseline_and_justified_raises(self):
        jscpd, machete = tool_paths(ROOT)
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            fixture = GateFixture(root, jscpd, machete)

            def justify(value: int) -> None:
                (root / JUSTIFICATIONS_NAME).write_text(
                    json.dumps(
                        {
                            "oversized_files.apps/mac/Sources/Big.swift": {
                                "value": value,
                                "reason": "fixture table, split tracked separately",
                            }
                        }
                    )
                )

            # Raising the baseline over origin/main needs a reason for that value.
            big = root / "apps/mac/Sources/Big.swift"
            big.write_text("".join(f"let distinct{i} = {i}\n" for i in range(900)))
            fixture.refresh_baseline()
            raised = fixture.gate()
            self.assertEqual(raised.returncode, 1)
            self.assertIn("UNJUSTIFIED BASELINE RAISE vs", raised.stderr)
            self.assertIn('"oversized_files.apps/mac/Sources/Big.swift"', raised.stderr)
            justify(900)
            self.assertEqual(fixture.gate().returncode, 0)

            # An improvement passes without editing the baseline, and is recorded.
            big.write_text("".join(f"let distinct{i} = {i}\n" for i in range(850)))
            fixture.mac_item.write_text(MAC_ITEM.replace(".padding(12)\n", ""))
            improved = fixture.gate()
            self.assertEqual(improved.returncode, 0, improved.stderr)
            self.assertIn(
                "below the baseline: file apps/mac/Sources/Big.swift: cap 900, actual 850; "
                "the file is lowered after a merge",
                improved.stdout,
            )
            self.assertIn("below the baseline: literal apps/mac/Sources/Item.swift", improved.stdout)
            measured = read_measured(fixture.root, head_commit(fixture.root))
            self.assertEqual(measured["oversized_files"], {"apps/mac/Sources/Big.swift": 850})
            fixture.refresh_baseline()
            justify(850)
            self.assertEqual(fixture.gate().returncode, 0)
            big.write_text("".join(f"let distinct{i} = {i}\n" for i in range(901)))
            regressed = fixture.gate()
            self.assertEqual(regressed.returncode, 1)
            self.assertIn(
                "REGRESSION: file apps/mac/Sources/Big.swift: cap 850, actual 901",
                regressed.stderr,
            )

    def test_full_gate_reports_a_new_file_spreading_a_central_object(self):
        jscpd, machete = tool_paths(ROOT)
        with tempfile.TemporaryDirectory() as directory:
            fixture = GateFixture(Path(directory), jscpd, machete)
            self.assertEqual(fixture.gate().returncode, 0)
            core = fixture.root / "engine/soyeht-engine/src"
            (core / "spread.rs").write_text("impl Core {\n}\n")
            grown = fixture.gate()
            self.assertEqual(grown.returncode, 1)
            self.assertIn("REGRESSION: central object core_impl_files: baseline 0", grown.stderr)
            # A count that drops passes, one that reaches 0 only when the change writes it.
            path = fixture.root / "scripts/quality_baseline.json"
            baseline = json.loads(path.read_text())
            baseline[CENTRAL_OBJECT_KEY]["core_impl_files"] = 2
            path.write_text(json.dumps(baseline))
            publish_as_origin_main(fixture.root)
            dropped = fixture.gate()
            self.assertEqual(dropped.returncode, 0, dropped.stderr)
            self.assertIn("central object core_impl_files: baseline 2, actual 1", dropped.stdout)
            (core / "spread.rs").unlink()
            emptied = fixture.gate()
            self.assertEqual(emptied.returncode, 1)
            self.assertIn("a count that reaches 0 is written", emptied.stderr)

    def test_unresolvable_base_fails_loudly(self):
        with tempfile.TemporaryDirectory() as directory:
            result = run_gate(Path(directory))
        self.assertEqual(result.returncode, 1)
        self.assertIn("cannot resolve the merge-base of origin/main", result.stderr)


def swift_item(prefix: str) -> str:
    return (
        f"struct {prefix}Item {{\n"
        "  let one = 1\n  let two = 2\n  let three = 3\n"
        "  let four = 4\n  let five = 5\n}\n"
    )


MAC_ITEM = swift_item("Mac") + ".padding(12)\n"
RAIL = (
    "struct AppRailFixture {\n"
    '  let graphite = "graphite"\n'
    '  let amber = "amber"\n'
    '  let indigo = "indigo"\n'
    '  let violet = "violet"\n'
    "}\n"
)


def first_line_with(text: str, fragment: str) -> str:
    return next(line for line in text.splitlines() if fragment in line)


def run_gate(root: Path) -> subprocess.CompletedProcess[str]:
    return subprocess.run(
        [sys.executable, str(ROOT / "scripts/check_quality.py"), "--root", str(root)],
        capture_output=True,
        text=True,
        timeout=600,
    )


class GateFixture:
    """A disposable repository whose measured baseline is merged on origin/main."""

    def __init__(self, root: Path, jscpd: Path, machete: str):
        self.root, self.jscpd, self.machete = root, jscpd, machete
        bin_dir = root / "scripts/quality/node_modules/.bin"
        bin_dir.mkdir(parents=True)
        (bin_dir / "jscpd").symlink_to(jscpd.resolve())
        self.crate = root / "engine/demo"
        (self.crate / "src").mkdir(parents=True)
        (root / "engine/Cargo.toml").write_text('[workspace]\nmembers = ["demo"]\n')
        (self.crate / "Cargo.toml").write_text(
            '[package]\nname = "demo"\nversion = "0.1.0"\nedition = "2021"\n'
        )
        (self.crate / "src/lib.rs").write_text(REPEATED_RUST)
        desktop = root / "apps/desktop/crates/demo"
        (desktop / "src").mkdir(parents=True)
        (root / "apps/desktop/Cargo.toml").write_text(
            '[workspace]\nmembers = ["crates/demo"]\n'
        )
        (desktop / "Cargo.toml").write_text(
            '[package]\nname = "demo"\nversion = "0.1.0"\nedition = "2021"\n'
        )
        (desktop / "src/lib.rs").write_text(REPEATED_RUST)
        for area, relative in (
            ("shared", "apps/shared/Sources/SoyehtClient/Item.swift"),
            ("dictation", "apps/dictation/Sources/SoyehtDictation/Item.swift"),
            ("ios", "apps/ios/Sources/Item.swift"),
        ):
            source = root / relative
            source.parent.mkdir(parents=True)
            source.write_text(swift_item(area.title()))
        self.mac_item = root / "apps/mac/Sources/Item.swift"
        self.mac_item.parent.mkdir(parents=True)
        self.mac_item.write_text(MAC_ITEM)
        self.rail = root / "apps/mac/Sources/AppRail.swift"
        self.rail.write_text(RAIL)
        # jscpd writes no report for a folder whose sources are too short to measure.
        (root / "scripts/tool.py").write_text(
            "def run(values):\n"
            + "".join(f"    value_{i} = values[{i}] + {i} * 2\n" for i in range(12))
            + "    return value_0\n"
        )
        # Every measured path is there (`blind_entries`), with enough source for jscpd to report.
        for name in ("apps/android/core/item.rs", "apps/android/app/src/Item.kt",
                     "apps/desktop/crates/soyeht-desktop/src/item.rs"):
            (root / name).parent.mkdir(parents=True)
            (root / name).write_text("".join(f"val a{i} = {i}\n" for i in range(20)))
        (root / "contracts").mkdir()
        core = root / "engine/soyeht-engine/src/core.rs"
        core.parent.mkdir(parents=True)
        core.write_text("pub struct Core {\n}\n")
        self.refresh_baseline()
        publish_as_origin_main(root)

    def refresh_baseline(self) -> None:
        measured = measure(self.root, self.jscpd, self.machete)
        baseline = baseline_from_measurement(measured)
        baseline[CENTRAL_OBJECT_KEY] = central_object_counts(self.root)
        (self.root / "scripts/quality_baseline.json").write_text(
            json.dumps(baseline)
        )

    def gate(self) -> subprocess.CompletedProcess[str]:
        return run_gate(self.root)


if __name__ == "__main__":
    unittest.main()
