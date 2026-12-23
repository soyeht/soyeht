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

import gate_base
import gate_plan
import gate_vectors
from gate_plan import Package, make_plan
from post_merge_lengths import LIST_FILE

PACKAGES = [
    Package("soyeht-protocol", "engine/soyeht-protocol", ()),
    Package("soyeht-platform", "engine/soyeht-platform", ()),
    Package("soyeht-process", "engine/soyeht-process", ("soyeht-platform",)),
    Package("soyeht-vcs", "engine/soyeht-vcs", ("soyeht-process", "soyeht-platform")),
    Package("soyeht-editor", "engine/soyeht-editor", ()),
    Package("soyeht-web", "engine/soyeht-web", ()),
    Package("soyeht-store", "engine/soyeht-store", ()),
    Package("soyeht-ptyd", "engine/soyeht-ptyd", ("soyeht-platform",)),
    Package("soyeht-mcp", "engine/soyeht-mcp", ("soyeht-protocol",)),
    Package("soyeht-engine", "engine/soyeht-engine",
            ("soyeht-protocol", "soyeht-vcs", "soyeht-editor", "soyeht-process", "soyeht-web",
             "soyeht-store", "soyeht-ptyd")),
    Package("soyeht-avatar", "engine/soyeht-avatar", ()),
    Package("soyeht-cli", "engine/soyeht-cli", ("soyeht-protocol", "soyeht-platform", "soyeht-avatar")),
]
DESKTOP_DEPS = {"soyeht-protocol", "soyeht-platform"}
EVERYTHING = ("always", "engine", "desktop", "android_core", "swift", "swift_vectors", "protocol_vectors",
              "typescript", "e2e")
# A change under scripts/ also selects the unit tests of the gate scripts.
EVERYTHING_AND_SCRIPTS = (
    "always", "gate_scripts", "engine", "desktop", "android_core", "swift", "swift_vectors", "protocol_vectors",
    "typescript", "e2e",
)


def plan(*files: str):
    return make_plan(list(files), PACKAGES, DESKTOP_DEPS)


def tracked_files(*paths: str) -> list[str]:
    return subprocess.check_output(["git", "ls-files", *paths], cwd=gate_plan.ROOT, text=True).splitlines()


class AreaTests(unittest.TestCase):
    def test_docs_only_selects_always(self):
        result = plan("docs/adr/0089-fast-gate.md", "AGENTS.md", "apps/desktop/README.md",
                      "design/soyeht-desktop.pen")
        self.assertEqual(result.areas, ("always",))
        self.assertEqual(result.review, "optional")
        for area in ("desktop", "e2e", "gate_scripts"):
            self.assertNotIn(area, result.areas)

    def test_markdown_outside_the_document_directories_is_not_a_document(self):
        self.assertEqual(plan("tools/NOTES.md").areas, EVERYTHING)
        self.assertIn("soyeht-web", plan("engine/soyeht-web/NOTES.md").engine_crates)

    def test_ratchet_data_is_not_gate_tooling(self):
        for path in ("scripts/quality_baseline.json", "scripts/quality_baseline_justifications.json",
                     "scripts/dead_pub_allowlist.json", "scripts/dead_public_swift_allowlist.json",
                     "scripts/mac_path_fields_allowlist.json", "scripts/other_allowlist.json"):
            with self.subTest(path=path):
                self.assertEqual(plan(path).areas, ("always", "gate_scripts"))

    def test_empty_change_selects_always(self):
        self.assertEqual(plan().areas, ("always",))

    def test_an_engine_crate_selects_it_and_its_reverse_dependencies(self):
        result = plan("engine/soyeht-vcs/src/lib.rs")
        self.assertEqual(result.areas, ("always", "engine", "swift", "e2e"))
        self.assertEqual(result.engine_crates, ("soyeht-engine", "soyeht-vcs"))

    def test_unit_tests_do_not_follow_the_edges_that_only_integration_tests_use(self):
        # A sibling-binary test (the CLI starts the engine) runs after the merge, not before it.
        self.assertEqual(plan("engine/soyeht-mcp/src/main.rs").engine_crates, ("soyeht-mcp",))
        self.assertNotIn("soyeht-cli", plan("engine/soyeht-ptyd/src/lib.rs").engine_crates)
        self.assertNotIn("soyeht-platform", plan("engine/soyeht-editor/src/lib.rs").engine_crates)

    def test_an_engine_change_that_reaches_a_program_selects_swift_for_its_integration_test(self):
        # `swift:test-shared-fast` runs the Swift client against the programs the suites start;
        # the rest of the Swift tests stay with the full tier.
        for path in ("engine/soyeht-engine/src/x.rs", "engine/soyeht-ptyd/src/x.rs",
                     "engine/soyeht-cli/src/x.rs", "engine/soyeht-store/src/x.rs"):
            with self.subTest(path=path):
                self.assertIn("swift", plan(path).areas)
                self.assertIn("e2e", plan(path).areas)

    def test_a_crate_the_desktop_uses_selects_desktop_too(self):
        self.assertEqual(plan("engine/soyeht-platform/src/fs.rs").areas,
                         ("always", "engine", "desktop", "android_core", "swift", "e2e"))
        self.assertIsNotNone(plan("engine/soyeht-platform/src/fs.rs").engine_crates)

    def test_an_engine_file_outside_every_crate_tests_the_workspace(self):
        result = plan("engine/rustfmt.toml")
        self.assertEqual(result.areas, EVERYTHING)
        self.assertIsNone(result.engine_crates)

    def test_unreadable_workspace_selects_every_code_area(self):
        result = make_plan(["engine/soyeht-vcs/src/lib.rs"], None, set())
        self.assertEqual(result.areas, EVERYTHING)
        self.assertIsNone(result.engine_crates)
        self.assertEqual(make_plan(["docs/a.md"], None, set()).areas, EVERYTHING)

    def test_desktop_only(self):
        result = plan("apps/desktop/crates/soyeht-desktop/src/app.rs")
        self.assertEqual(result.areas, ("always", "desktop"))

    def test_swift_and_dictation(self):
        # The app builds and the dictation tests have no fast step; the full tier runs them.
        for path in ("apps/mac/Sources/Foo.swift", "apps/ios/Sources/Foo.swift", "apps/dictation/Sources/A.swift"):
            with self.subTest(path=path):
                self.assertEqual(plan(path).areas, ("always", "swift"))

    def test_the_shared_package_and_the_protocol_package_also_run_the_swift_vector_tests(self):
        for path in ("apps/shared/Sources/A.swift", "apps/shared/Tests/SoyehtClientTests/A.swift",
                     "contracts/swift/Package.swift"):
            with self.subTest(path=path):
                self.assertEqual(plan(path).areas, ("always", "swift", "swift_vectors"))

    def test_the_android_core_is_in_the_fast_tier_and_the_app_build_only_in_the_full_one(self):
        # A Gradle build, two NDK builds and a first download are too much for the fast tier
        # (ADR 0134): the path selects an area that only the full tier has steps for.
        for path in ("apps/android/app/src/main/kotlin/A.kt", "apps/android/core/src/lib.rs",
                     "apps/android/Cargo.lock"):
            with self.subTest(path=path):
                self.assertEqual(plan(path).areas, ("always", "android_core", "android_app"))
        self.assertIn("android_app", gate_plan.FULL_ONLY_AREAS)
        self.assertNotIn("android_core", gate_plan.FULL_ONLY_AREAS)
        # What the core reuses selects it: the client, and the engine crates the desktop builds on.
        for path in ("apps/desktop/crates/soyeht-client/src/engine.rs", "engine/soyeht-protocol/src/lib.rs",
                     "engine/soyeht-platform/src/fs.rs"):
            with self.subTest(path=path):
                self.assertIn("android_core", plan(path).areas)
        self.assertNotIn("android_core", plan("apps/desktop/crates/soyeht-desktop/src/app.rs").areas)
        self.assertNotIn("android_core", plan("engine/soyeht-vcs/src/lib.rs").areas)

    def test_typescript(self):
        self.assertEqual(plan("contracts/typescript/src/x.ts").areas, ("always", "typescript"))

    def test_cross_cutting_paths_select_every_code_area(self):
        for path in (
            "contracts/protocol.json",
            "contracts/profiles.json",
            "contracts/design-tokens.json",
            "contracts/generate.py",
            "contracts/vectors/a-vector-nobody-declared.json",
            "engine/soyeht-protocol/src/lib.rs",
            "scripts/check_all.sh",
            "scripts/gate_plan.py",
            "scripts/e2e.py",
            ".github/workflows/check-all.yml",
            "engine/Cargo.lock",
            "apps/desktop/Cargo.toml",
            "rust-toolchain.toml",
        ):
            with self.subTest(path=path):
                result = plan(path)
                scripts = path.startswith("scripts/") or path == "contracts/generate.py"
                self.assertEqual(result.areas, EVERYTHING_AND_SCRIPTS if scripts else EVERYTHING)
                self.assertIsNone(result.engine_crates)

    def test_unknown_paths_select_everything(self):
        self.assertEqual(plan("tools/new/thing.bin").areas, EVERYTHING)

    def test_prompts_compiled_into_the_engine_are_not_documentation(self):
        result = plan("docs/contracts/prompts/harness-switch.en.md")
        self.assertEqual(result.areas, EVERYTHING)

    def test_areas_combine(self):
        result = plan("docs/x.md", "apps/desktop/crates/a/src/b.rs", "engine/soyeht-editor/src/lib.rs")
        self.assertEqual(result.areas, ("always", "engine", "desktop", "swift", "e2e"))
        self.assertIn("soyeht-editor", result.engine_crates)

    def test_full_plan_has_every_area(self):
        self.assertEqual(gate_plan.full_plan().areas, gate_plan.ALL_AREAS)

    def test_files_that_other_directories_read(self):
        project = plan("apps/mac/SoyehtMac.xcodeproj/project.pbxproj")
        self.assertEqual(project.areas, ("always", "engine", "swift", "e2e"))
        self.assertIn("soyeht-engine", project.engine_crates)
        fonts = plan("apps/mac/Resources/Fonts/Inter.ttf")
        self.assertEqual(fonts.areas, ("always", "desktop", "swift"))
        icons = plan("apps/shared/Sources/SoyehtClient/Resources/ProviderIcons.xcassets/a.png")
        self.assertIn("desktop", icons.areas)
        self.assertIn("swift", icons.areas)

    def test_gate_scripts_upgrade_the_run_to_the_full_tier(self):
        for path in ("scripts/check_all.sh", "scripts/gate_plan.py", "scripts/post_merge.py",
                     "scripts/e2e_agents.py", "scripts/check_mac.sh", "scripts/check_watchos.sh",
                     ".github/workflows/check-all.yml"):
            with self.subTest(path=path):
                self.assertEqual(plan(path).upgrade, (path,))
        for path in ("scripts/check_quality.py", "docs/a.md", "engine/soyeht-web/src/lib.rs"):
            with self.subTest(path=path):
                self.assertEqual(plan(path).upgrade, ())
        self.assertIn("GATE_UPGRADE=scripts/check_all.sh", gate_plan.render_shell(plan("scripts/check_all.sh")))

    def test_the_new_gate_scripts_upgrade_the_run_too(self):
        for path in ("scripts/main_watch.py", "scripts/remote_gate.sh", "scripts/post_merge_hosts.py",
                     "scripts/post_merge_gate.py", "scripts/post_merge_investigate.py",
                     "scripts/post_merge_culprit.py", "scripts/post_merge_editor.py",
                     "scripts/post_merge_records.py", "scripts/post_merge_mac.py"):
            with self.subTest(path=path):
                self.assertEqual(plan(path).upgrade, (path,))
                self.assertEqual(plan(path).areas, EVERYTHING_AND_SCRIPTS)

    def test_a_test_only_change_of_the_gate_scripts_stays_in_the_fast_tier(self):
        for path in ("scripts/test_gate_plan.py", "scripts/test_post_merge.py", "scripts/test_main_watch.py",
                     "scripts/test_gate_list.py", "scripts/test_tcc_guard.py", "scripts/test_check_quality.py",
                     "scripts/test_post_merge_fixtures.py", "scripts/test_post_merge_load.py",
                     "scripts/test_packaging_fixtures.py"):
            with self.subTest(path=path):
                result = plan(path)
                self.assertEqual(result.upgrade, ())
                self.assertEqual(result.areas, ("always", "gate_scripts"))
                self.assertEqual(result.review, "required")  # a weaker test is a reviewer's call
        # Beside the script it tests, the script decides.
        both = plan("scripts/test_post_merge.py", "scripts/post_merge.py")
        self.assertEqual(both.upgrade, ("scripts/post_merge.py",))
        self.assertEqual(both.areas, EVERYTHING_AND_SCRIPTS)

    def test_only_unit_tests_of_the_scripts_directory_are_test_only(self):
        self.assertFalse(gate_plan.gate_test("scripts/not_a_test.py"))
        self.assertFalse(gate_plan.gate_test("scripts/test_data.json"))
        self.assertFalse(gate_plan.gate_test("scripts/quality/test_x.py"))
        self.assertEqual(plan("scripts/quality/test_x.py").areas, EVERYTHING_AND_SCRIPTS)


# A condition that a Mac and the Linux runner answer differently: a system (Windows and Android are neither),
# a vendor, a C library or a processor, in a `cfg` of either sign.
SYSTEM_CONDITION = r'\btarget_(?:os\s*=\s*"(?!windows"|android")|(?:vendor|arch|env)\s*=\s*")'
# The same question asked at run time (the suffixes of programs are the same on both), and the C types and
# constants that differ: a cast that one system needs is a lint error on the other. A path of one system's
# standard library inside `#[cfg(unix)]` does not compile on the other, and a foreign function is its own.
SYSTEM_USE = re.compile(SYSTEM_CONDITION + r"|\benv::consts::(?!EXE_|FAMILY)|\bconsts::(?:OS|ARCH|DLL_\w+)\b"
                        r"|\blibc::|\buse\s+libc\b|\bos::(?:linux|macos|darwin)\b|\bextern\s+\"C\"\s*\{")
GATED_MODULE = re.compile(r"((?:#\[[^\]]*\]\s*)+)(?:pub(?:\([^)]*\))?\s+)?mod\s+(\w+)\s*;")
BUILD_SCRIPT = re.compile(r"engine/[^/]+/build\.rs")
# A file of Linux alone: a Mac compiles nothing of it, so nothing in it can fail there.
LINUX_FILE = re.compile(r'^#!\[cfg\(target_os = "linux"\)\]$', re.MULTILINE)


def macos_places(sources: dict[str, str]) -> set[str]:
    """The paths of the engine's `sources` (Rust files and manifests) that can differ on macOS. A module that
    a `cfg` admits on some systems only counts with all its files, which need not say so themselves."""
    found = {path for path in sources if BUILD_SCRIPT.fullmatch(path)}
    for path, text in sources.items():
        code = "\n".join(line for line in text.splitlines() if not line.lstrip().startswith("//"))
        if LINUX_FILE.search(code):
            continue
        if SYSTEM_USE.search(code) or (path.endswith("Cargo.toml") and re.search(r"^build\s*=\s*\"", code, re.MULTILINE)):
            found.add(path)
        file = Path(path)
        for attributes, name in GATED_MODULE.findall(code):
            if re.search(SYSTEM_CONDITION, attributes):
                names = [f"{name}.rs", f"{name}/", *re.findall(r'path\s*=\s*"([^"]+)"', attributes)]
                places = tuple(f"{directory.as_posix()}/{each}" for directory in (file.parent, file.with_suffix(""))
                               for each in names)
                found.update(other for other in sources if other.startswith(places))
    return found


class MacosEngineTests(unittest.TestCase):
    """`MACOS_ENGINE`: the engine code that the hosted check lints and tests on its Mac too."""

    def test_every_place_of_the_engine_that_can_differ_on_macos_is_in_the_rule(self):
        found = macos_places({path: (gate_plan.ROOT / path).read_text() for path in tracked_files("engine")
                              if path.endswith((".rs", "Cargo.toml"))})
        self.assertTrue(found)
        self.assertEqual(sorted(path for path in found if not gate_plan.differs_on_macos(path)), [],
                         "add the path to MACOS_ENGINE of gate_plan.py")

    def test_the_scan_sees_every_form(self):
        for text in ('#[cfg(target_os = "macos")]', '#[cfg(target_os = "ios")]', '#[cfg(not(target_os = "linux"))]',
                     'if cfg!(target_os="linux") {', '#[cfg(target_vendor = "apple")]', '#[cfg(target_arch = "x86_64")]',
                     "match std::env::consts::OS {", "use std::env::consts::{ARCH, OS};", "consts::ARCH.to_owned()",
                     '#[cfg(all(unix, not(target_env = "musl")))]', "use std::os::linux::fs::MetadataExt;",
                     "std::os::macos::fs::MetadataExt::st_flags(&m)", 'unsafe extern "C" {', "use libc as c;",
                     "mode as libc::c_uint", "use libc::{c_int, mode_t};", '#![cfg(any(target_os = "linux", target_os = "macos"))]'):
            with self.subTest(text=text):
                self.assertEqual(macos_places({"engine/a/src/lib.rs": text}), {"engine/a/src/lib.rs"})
        for text in ("#[cfg(unix)]", "#[cfg(not(windows))]", '#[cfg(target_os = "windows")]', "std::env::consts::EXE_SUFFIX",
                     "/// As `std::env::consts::OS` spells it.", '// target_os = "macos"', "std::f64::consts::PI",
                     "std::os::unix::fs::MetadataExt", 'extern "C" fn handler(_: i32) {}',
                     '//! Tests.\n#![cfg(target_os = "linux")]\nuse libc::c_int;'):
            with self.subTest(text=text):
                self.assertEqual(macos_places({"engine/a/src/lib.rs": text}), set())

    def test_the_scan_follows_a_gated_module_to_its_files_and_finds_a_build_script(self):
        gate = '#[cfg(target_os = "macos")]\n#[allow(dead_code)]\npub(crate) mod x;\nmod y;\n'
        for parent, files in (("src/lib.rs", ("src/x.rs", "src/x/z.rs")), ("src/a.rs", ("src/a/x.rs",)),
                              ("src/a/mod.rs", ("src/a/x/mod.rs",))):
            with self.subTest(parent=parent):
                sources = {"engine/a/" + path: "" for path in (*files, "src/y.rs", "src/a/y.rs", "src/xy.rs")}
                self.assertEqual(macos_places({"engine/a/" + parent: gate, **sources}),
                                 {"engine/a/" + path for path in (parent, *files)})
        renamed = {"engine/a/src/lib.rs": '#[cfg_attr(target_os = "macos", path = "mac.rs")]\nmod x;', "engine/a/src/mac.rs": ""}
        self.assertEqual(macos_places(renamed), set(renamed))
        self.assertEqual(macos_places({"engine/a/build.rs": "", "engine/a/src/build.rs": ""}), {"engine/a/build.rs"})
        self.assertEqual(macos_places({"engine/a/Cargo.toml": '[package]\nbuild = "gen.rs"\n'}), {"engine/a/Cargo.toml"})

    def test_the_rule_names_only_what_exists(self):
        files = tracked_files()
        self.assertEqual([entry for entry in gate_plan.MACOS_ENGINE
                          if not any(path.startswith(entry) for path in files)], [])

    def test_other_engine_code_and_documents_are_not_in_it(self):
        for path in ("engine/soyeht-store/src/lib.rs", "engine/soyeht-engine/src/core.rs", "apps/mac/Sources/A.swift",
                     "engine/soyeht-platform/README.md"):
            self.assertFalse(gate_plan.differs_on_macos(path), path)


class DesktopTestSelectionTests(unittest.TestCase):
    """The desktop runs its whole `cargo test` (check_all.sh `desktop:test`) whenever it is selected."""

    def test_a_desktop_only_change_selects_the_desktop_and_nothing_that_needs_the_engine(self):
        # The window's own code; the client is what the Android core reuses, so it selects that too.
        for path, areas in (("apps/desktop/crates/soyeht-client/tests/engine.rs",
                             ("always", "desktop", "android_core")),
                            ("apps/desktop/crates/soyeht-desktop/src/app.rs", ("always", "desktop"))):
            with self.subTest(path=path):
                result = plan(path)
                self.assertEqual(result.areas, areas)
                self.assertNotIn("e2e", result.areas)
                self.assertNotIn("gate_scripts", result.areas)

    def test_an_engine_crate_the_desktop_depends_on_selects_the_desktop_tests_too(self):
        self.assertIn("desktop", plan("engine/soyeht-protocol/src/lib.rs").areas)
        self.assertIn("desktop", plan("engine/soyeht-platform/src/fs.rs").areas)


class EndToEndSelectionTests(unittest.TestCase):
    """e2e runs when the engine selection is the workspace or reaches a program the suites start."""

    def test_an_engine_core_change_selects_e2e(self):
        for path in ("engine/soyeht-engine/src/core.rs", "engine/soyeht-engine/src/usage/probe.rs",
                     "engine/soyeht-store/src/lib.rs"):
            with self.subTest(path=path):
                result = plan(path)
                self.assertIn("e2e", result.areas)
                self.assertIn("soyeht-engine", result.engine_crates)

    def test_each_program_the_suites_start_selects_e2e(self):
        for path in ("engine/soyeht-ptyd/src/lib.rs", "engine/soyeht-cli/src/main.rs",
                     "engine/soyeht-mcp/src/main.rs", "engine/soyeht-engine/src/main.rs"):
            with self.subTest(path=path):
                self.assertIn("e2e", plan(path).areas)

    def test_a_library_crate_selects_e2e_when_a_program_depends_on_it(self):
        # soyeht-editor is a dependency of soyeht-engine, so its reverse closure holds the engine.
        result = plan("engine/soyeht-editor/src/lib.rs")
        self.assertEqual(result.engine_crates, ("soyeht-editor", "soyeht-engine"))
        self.assertEqual(result.areas, ("always", "engine", "swift", "e2e"))

    def test_a_library_crate_that_no_program_depends_on_does_not_select_e2e(self):
        leaf = [*PACKAGES, Package("soyeht-leaf", "engine/soyeht-leaf", ("soyeht-editor",))]
        result = make_plan(["engine/soyeht-leaf/src/lib.rs"], leaf, DESKTOP_DEPS)
        self.assertEqual(result.engine_crates, ("soyeht-leaf",))
        self.assertEqual(result.areas, ("always", "engine"))
        self.assertNotIn("swift", result.areas)

    def test_the_whole_workspace_selects_e2e(self):
        for path in ("engine/rustfmt.toml", "engine/Cargo.lock", "contracts/protocol.json"):
            with self.subTest(path=path):
                result = plan(path)
                self.assertIsNone(result.engine_crates)
                self.assertIn("e2e", result.areas)
        self.assertIn("e2e", make_plan(["engine/soyeht-vcs/src/lib.rs"], None, set()).areas)

    def test_prompts_and_project_files_that_the_engine_reads_select_e2e(self):
        self.assertIn("e2e", plan("docs/contracts/prompts/harness-switch.en.md").areas)
        self.assertIn("e2e", plan("apps/mac/SoyehtMac.xcodeproj/project.pbxproj").areas)

    def test_changes_that_do_not_reach_the_engine_do_not_select_e2e(self):
        for path in ("docs/adr/0089-fast-gate.md", "AGENTS.md", "apps/desktop/crates/a/src/b.rs",
                     "apps/shared/Sources/A.swift", "apps/mac/Sources/Foo.swift",
                     "contracts/typescript/src/x.ts", "scripts/test_gate_plan.py",
                     "scripts/quality_baseline.json"):
            with self.subTest(path=path):
                self.assertNotIn("e2e", plan(path).areas)


READERS = {
    "swift-only": ("apps/shared", "gate"),
    "avatar": ("apps/shared", "engine/soyeht-avatar"),
    "wire": ("contracts/swift", "contracts/typescript", "engine/soyeht-engine/tests", "engine/soyeht-protocol/tests"),
    "desktop": ("apps/desktop", "apps/shared"),
    "android": ("apps/android", "apps/desktop"),
    "engine": ("engine/soyeht-engine", "engine/soyeht-protocol"),
    "gone": ("engine/soyeht-gone",),
    "lost": ("apps/shared", "unclassified"),
    "unread": (),
}


def vector_plan(*names: str, files: tuple[str, ...] = ()):
    paths = [f"contracts/vectors/{name}.json" for name in names]
    return make_plan([*paths, *files], PACKAGES, DESKTOP_DEPS, vector_readers=READERS)


class VectorSelectionTests(unittest.TestCase):
    """A shared vector file selects the readers that the scan of `gate_vectors` finds, and nothing else."""

    def test_a_vector_read_only_by_swift_runs_the_swift_vector_tests_and_nothing_else(self):
        result = vector_plan("swift-only")
        self.assertEqual(result.areas, ("always", "swift_vectors"))
        self.assertEqual(result.vectors, ("swift-only.json: apps/shared",))

    def test_an_engine_reader_is_tested_alone_and_needs_no_program(self):
        result = vector_plan("avatar")
        self.assertEqual(result.areas, ("always", "engine", "swift_vectors"))
        # soyeht-cli depends on soyeht-avatar and is not tested: the vector is a test input.
        self.assertEqual(result.engine_crates, ("soyeht-avatar",))
        result = vector_plan("engine")
        self.assertEqual(result.engine_crates, ("soyeht-engine", "soyeht-protocol"))
        self.assertNotIn("e2e", result.areas)

    def test_the_tests_directory_of_a_crate_runs_in_the_fast_tier_only_for_the_protocol(self):
        result = vector_plan("wire")
        self.assertEqual(result.areas, ("always", "swift_vectors", "protocol_vectors", "typescript"))
        self.assertIsNone(result.engine_crates)
        self.assertEqual(result.vectors, ("wire.json: contracts/swift, contracts/typescript, "
                                          "engine/soyeht-engine/tests (after the merge), engine/soyeht-protocol/tests",))

    def test_a_vector_the_desktop_reads_selects_the_desktop_and_the_android_core_only_when_it_reads_it(self):
        self.assertEqual(vector_plan("desktop").areas, ("always", "desktop", "swift_vectors"))
        self.assertEqual(vector_plan("android").areas, ("always", "desktop", "android_core"))

    def test_a_vector_without_a_reader_found_selects_everything(self):
        for name in ("unread", "gone", "lost", "never-scanned"):
            with self.subTest(vector=name):
                self.assertEqual(vector_plan(name).areas, EVERYTHING)
                self.assertIsNone(vector_plan(name).engine_crates)

    def test_the_vectors_add_to_the_other_changes(self):
        result = vector_plan("avatar", files=("engine/soyeht-engine/src/core.rs",))
        self.assertIn("e2e", result.areas)
        self.assertEqual({"soyeht-avatar", "soyeht-engine"} - set(result.engine_crates), set())

    def test_a_file_under_the_vectors_that_is_no_vector_is_not_one(self):
        for path in ("contracts/vectors/README.md", "contracts/vectors/sub/tasks.json"):
            with self.subTest(path=path):
                self.assertEqual(plan(path).vectors, ())

    def test_the_sources_are_scanned_only_for_a_change_that_holds_a_vector_and_a_failed_scan_widens(self):
        with mock.patch.object(gate_vectors, "readers", return_value=READERS) as scan:
            plan("apps/desktop/crates/a/src/b.rs")
            scan.assert_not_called()
            plan("contracts/vectors/swift-only.json")
            scan.assert_called_once()
        with mock.patch.object(gate_vectors, "readers", side_effect=OSError):
            self.assertEqual(plan("contracts/vectors/swift-only.json").areas, EVERYTHING)

    def test_the_text_says_which_readers_a_vector_selected(self):
        text = gate_plan.render_text(vector_plan("avatar"), "fast")
        self.assertIn("vector:  avatar.json: apps/shared, engine/soyeht-avatar", text)
        self.assertIn("engine tests: soyeht-avatar", text)


class GateScriptsSelectionTests(unittest.TestCase):
    """The unit tests of the gate scripts run when something that could break them changed."""

    def test_a_change_to_the_scripts_selects_their_tests(self):
        for path in ("scripts/check_quality.py", "scripts/test_check_quality.py", "scripts/post_merge.py",
                     "scripts/check_all.sh", "scripts/quality_baseline.json", "scripts/quality/x.js",
                     "contracts/generate.py", "contracts/test_generator.py", ".githooks/pre-push"):
            with self.subTest(path=path):
                self.assertIn("gate_scripts", plan(path).areas)

    def test_other_changes_do_not(self):
        for path in ("docs/adr/0089-fast-gate.md", "AGENTS.md", "engine/soyeht-engine/src/core.rs",
                     "apps/desktop/crates/a/src/b.rs", "apps/shared/Sources/A.swift",
                     "contracts/protocol.json", "contracts/vectors/messages.json",
                     "contracts/typescript/src/x.ts", "contracts/swift/Package.swift"):
            with self.subTest(path=path):
                self.assertNotIn("gate_scripts", plan(path).areas)

    def test_the_full_tier_has_them(self):
        self.assertIn("gate_scripts", gate_plan.full_plan().areas)
        self.assertIn("e2e", gate_plan.full_plan().areas)

    def test_the_unit_tests_of_the_plan_stay_in_the_always_area(self):
        # test_gate_plan reads engine and desktop sources (CROSS_READS), so any change can break it.
        text = (gate_plan.ROOT / "scripts/check_all.sh").read_text()
        self.assertRegex(text, r"(?m)^step always both gate-plan:unit ")


class ReviewTests(unittest.TestCase):
    def test_required_paths(self):
        for path in (
            "engine/soyeht-engine/src/core.rs",
            "engine/soyeht-engine/src/core_lock.rs",
            "engine/soyeht-engine/src/dispatch.rs",
            "engine/soyeht-engine/src/server.rs",
            "engine/soyeht-engine/src/agents/mcp.rs",
            "engine/soyeht-store/src/lib.rs",
            "engine/soyeht-protocol/src/lib.rs",
            "contracts/protocol.json",
            "contracts/profiles.json",
            "engine/soyeht-engine/src/ui_attestation.rs",
            "engine/soyeht-web/src/permissions.rs",
            "engine/soyeht-ptyd/src/lib.rs",
            "engine/soyeht-platform/src/anything.rs",
            "engine/soyeht-vcs/src/carry/clone.rs",
            "engine/soyeht-vcs/tests/carry_refusals.rs",
            "engine/soyeht-web/Cargo.toml",
            "Cargo.lock",
            "scripts/quality_baseline_justifications.json",
            "scripts/dead_pub_allowlist.json",
            "scripts/dead_public_swift_allowlist.json",
            "scripts/mac_path_fields_allowlist.json",
            "apps/mac/Sources/EditorView.swift",
            "apps/desktop/crates/soyeht-desktop/src/editor_view.rs",
            "apps/desktop/crates/soyeht-client/src/editor/state.rs",
            "engine/soyeht-editor/src/lib.rs",
            "engine/soyeht-engine/src/editor/mod.rs",
            "engine/soyeht-platform/src/fs.rs",
            "engine/soyeht-onnx-runtime/src/load.rs",
            "engine/soyeht-avatar-build/src/models.rs",
            "engine/soyeht-cli/src/avatar_program.rs",
            "engine/soyeht-cli/src/avatar_build/program.rs",
            "apps/mac/SoyehtAvatarBuild.entitlements",
            "engine/soyeht-engine/src/auth.rs",
            "engine/soyeht-engine/src/push/mod.rs",
            "engine/soyeht-engine/src/moves/clone.rs",
            "scripts/check_all.sh",
            "apps/desktop/crates/soyeht-voice-providers/src/vault.rs",
            "apps/desktop/crates/soyeht-voice-providers/src/cloud/store.rs",
            "apps/desktop/crates/soyeht-voice-providers/src/cloud/transport.rs",
            "apps/desktop/crates/soyeht-desktop/src/voice_models.rs",
            "apps/desktop/crates/soyeht-desktop/src/cloud_providers.rs",
            "apps/desktop/crates/soyeht-desktop/src/cloud_form.rs",
            "apps/desktop/crates/soyeht-desktop/src/composer_field.rs",
            "engine/soyeht-process/src/curl.rs",
            "apps/shared/Sources/SoyehtClient/CloudSpeech.swift",
            "apps/shared/Sources/SoyehtClient/CloudSpeechStore.swift",
            "apps/shared/Sources/SoyehtClient/CloudSpeechTransport.swift",
            "apps/shared/Sources/SoyehtClient/CloudSpeechConfiguration.swift",
            "apps/shared/Sources/SoyehtClient/ProviderKeyVault.swift",
            "contracts/vectors/voice-providers.json",
        ):
            with self.subTest(path=path):
                self.assertEqual(plan(path).review, "required")

    def test_optional_paths(self):
        for path in (
            "docs/adr/0001.md",
            "apps/desktop/crates/soyeht-desktop/src/app.rs",
            "apps/desktop/crates/soyeht-voice-providers/src/descriptor.rs",
            "apps/shared/Sources/SoyehtClient/CloudSpeechRecognizer.swift",
            "engine/soyeht-engine/src/settings.rs",
            "engine/soyeht-web/src/lib.rs",
            "scripts/quality_baseline.json",
        ):
            with self.subTest(path=path):
                self.assertEqual(plan(path).review, "optional")


class RenderTests(unittest.TestCase):
    def test_shell_output_is_assignments_only(self):
        text = gate_plan.render_shell(plan("engine/soyeht-vcs/src/lib.rs"))
        self.assertIn("GATE_AREAS='always engine swift e2e'", text)
        self.assertIn("GATE_ENGINE_TEST_ARGS='-p soyeht-engine -p soyeht-vcs'", text)

    def test_shell_output_for_everything_tests_the_workspace(self):
        self.assertIn("GATE_ENGINE_TEST_ARGS=--workspace", gate_plan.render_shell(plan("scripts/x.py")))

    def test_text_names_the_deferred_areas(self):
        text = gate_plan.render_text(plan("docs/a.md"), "fast")
        self.assertIn("after the merge only: dictation mac_app ios_app android_app editor_perf timing", text)
        self.assertIn("the other Swift tests", text)
        self.assertNotIn("e2e", text.split("after the merge only:")[1])

    def test_cargo_metadata_is_turned_into_packages(self):
        raw = [
            {"name": "a", "manifest_path": str(gate_plan.ROOT / "engine/a/Cargo.toml"),
             "dependencies": [{"name": "b"}, {"name": "serde"}]},
            {"name": "b", "manifest_path": str(gate_plan.ROOT / "engine/b/Cargo.toml"),
             "dependencies": []},
        ]
        packages = gate_plan.to_packages(raw)
        self.assertEqual(packages[0], Package("a", "engine/a", ("b",)))

    def test_desktop_dependencies_in_the_engine(self):
        raw = [{"name": "client", "dependencies": [
            {"name": "soyeht-protocol", "path": str(gate_plan.ROOT / "engine/soyeht-protocol")},
            {"name": "local", "path": str(gate_plan.ROOT / "apps/desktop/crates/local")},
            {"name": "serde"},
        ]}]
        self.assertEqual(gate_plan.desktop_engine_dependencies(raw), {"soyeht-protocol"})


UP = re.compile(r"(?:\.\./)+[\w./-]*")


def crate_packages() -> list[Package]:
    packages = []
    for manifest in sorted(gate_plan.ROOT.glob("engine/*/Cargo.toml")):
        name = re.search(r'(?m)^name\s*=\s*"([^"]+)"', manifest.read_text())
        packages.append(Package(name.group(1), manifest.parent.relative_to(gate_plan.ROOT).as_posix(), ()))
    return packages


def reads_leaving_the_crate():
    """(source file, repository path) for each literal that climbs out of its crate."""
    roots = [(gate_plan.ROOT / "engine", 2), (gate_plan.ROOT / "apps/desktop/crates", 3)]
    for top, depth in roots:
        for source in sorted(top.rglob("*.rs")):
            relative = source.relative_to(gate_plan.ROOT)
            if "target" in relative.parts:
                continue
            crate = gate_plan.ROOT.joinpath(*relative.parts[:depth])
            text = source.read_text(errors="replace")
            for literal in re.findall(r'"([^"\n]*)"', text):
                for climb in UP.findall(literal):
                    # Cut a format placeholder: only the fixed prefix names a file.
                    fixed = climb.split("{")[0]
                    for origin in (source.parent, crate):
                        target = (origin / fixed).resolve()
                        inside = target == crate or crate in target.parents
                        if target.exists() and not inside and gate_plan.ROOT in target.parents:
                            yield relative.as_posix(), target.relative_to(gate_plan.ROOT).as_posix()


# (engine source, path it names) -> why that literal is no read of this repository. An entry that no
# longer names such a literal fails the test.
NOT_A_READ_OF_THIS_REPOSITORY = {
    ("engine/soyeht-engine/src/editor/project_paths.rs", "docs"): "a folder of the project a test creates",
    ("engine/soyeht-engine/src/editor/project_watch_tests.rs", "docs"): "a folder of the project a test creates",
    ("engine/soyeht-engine/src/tasks/drift.rs", "docs/adr"): "a folder of the workspace whose tasks are checked",
    ("engine/soyeht-engine/src/tasks/drift.rs", "docs/contracts"): "a folder of the workspace whose tasks are checked",
    ("engine/soyeht-engine/src/tasks/drift.rs", "docs/contracts/03-workspace-tasks.md"):
        "a file of the workspace whose tasks are checked",
}


def git_files(path: str = ".") -> list[str]:
    output = subprocess.run(["git", "ls-files", "-z", "--", path], cwd=gate_plan.ROOT,
                            capture_output=True, text=True, check=True).stdout
    return [name for name in output.split("\0") if name]


def path_from_the_root(literal: str, tracked: set[str]) -> str | None:
    """The path outside `engine/` that a Rust literal names from the root of the repository, or None.

    `"{root}/docs/a.md"` names `docs/a.md`, and after a placeholder a file of the root counts too. A bare
    `"README.md"` or `".gitignore"` does not: the engine's sources use those names for files of any project."""
    rest = re.sub(r"^\{[^{}]*\}/", "", literal)
    fixed = rest.split("{")[0].rstrip("/")
    named = fixed in tracked and ("/" in fixed or rest != literal) or fixed + "/" in tracked
    return fixed if named and fixed.split("/")[0] != "engine" else None


def files_and_folders(files: list[str]) -> set[str]:
    """The files, and each folder that holds one, with a `/` at its end."""
    return {*files, *(f"{folder}/" for name in files for folder in Path(name).parents if folder.name)}


def engine_paths_from_the_root():
    """(source file, repository path) for each literal of an engine source that names an existing path from
    the root, outside `engine/`: joined to a climb made with `parent()`, it is a read that
    `reads_leaving_the_crate` cannot see."""
    tracked = files_and_folders(git_files())
    for source in git_files("engine"):
        if source.endswith(".rs"):
            for literal in re.findall(r'"([^"\n]*)"', (gate_plan.ROOT / source).read_text(errors="replace")):
                if fixed := path_from_the_root(literal, tracked):
                    yield source, fixed


class CrossReadTests(unittest.TestCase):
    def test_every_read_that_leaves_a_crate_is_covered_by_the_plan(self):
        packages = crate_packages()
        desktop_deps = {"soyeht-protocol", "soyeht-platform"}
        seen = set(reads_leaving_the_crate())
        self.assertTrue(seen, "the scan found no cross-directory read; fix the scan")
        problems = []
        for source, target in sorted(seen):
            if gate_vectors.vector_name(target):
                continue  # a vector file selects the readers that its scan finds (test_gate_vectors)
            result = make_plan([target], packages, desktop_deps)
            if source.startswith("apps/desktop/"):
                covered = "desktop" in result.areas
            else:
                consumer = next(p.name for p in packages if source.startswith(p.directory + "/"))
                covered = "engine" in result.areas and (
                    result.engine_crates is None or consumer in result.engine_crates
                )
            if not covered:
                problems.append(f"{source} reads {target}, which does not select its tests; add it to CROSS_READS")
        self.assertEqual(problems, [])

    def test_the_known_reads_are_found(self):
        seen = set(reads_leaving_the_crate())
        self.assertIn(("engine/soyeht-engine/src/ui_attestation.rs", "apps/mac/SoyehtMac.xcodeproj/project.pbxproj"), seen)
        self.assertTrue(any(source.endswith("fonts.rs") and "mac/Resources/Fonts" in target for source, target in seen))


class CanBreakTests(unittest.TestCase):
    """The question the culprit search asks: whether a change can break a step of an area."""

    # What the commit changed that a timing step on a loaded host once blamed (ADR 0092).
    DESKTOP_CHANGE = [
        "THIRD-PARTY-NOTICES.txt", "apps/android/Cargo.lock", "apps/desktop/Cargo.lock", "apps/desktop/Cargo.toml",
        "apps/desktop/crates/soyeht-client/src/engine/remote.rs", "contracts/vectors/own-address.json",
        "docs/contracts/22-remote-machines.md", "scripts/dead_pub_allowlist.json",
    ]

    def can_break(self, *files, area="timing", packages=PACKAGES, vector_readers=None):
        readers = vector_readers or {"own-address": ("apps/desktop",)}
        with mock.patch.object(gate_plan, "read_workspaces", lambda root: (packages, DESKTOP_DEPS)), \
                mock.patch.object(gate_vectors, "readers", lambda root: readers):
            return gate_plan.can_break(area, list(files), gate_plan.ROOT)

    def test_a_change_that_selects_no_engine_cannot_break_an_engine_step(self):
        unread = [path for path in self.DESKTOP_CHANGE if not path.startswith(gate_plan.READ_BY_ENGINE_TESTS)]
        self.assertFalse(self.can_break(*self.DESKTOP_CHANGE, area="timing"))
        for area in gate_plan.ENGINE_STEP_AREAS:
            with self.subTest(area=area):
                self.assertFalse(self.can_break(*unread, area=area))
                self.assertFalse(self.can_break(area=area))
        # The fast tier stays as wide as it was for the same change.
        self.assertIn("engine", plan("apps/desktop/Cargo.lock").areas)
        self.assertIn("engine", plan("THIRD-PARTY-NOTICES.txt").areas)

    def test_a_source_that_an_engine_test_walks_can_break_the_engine_steps(self):
        # A listener bound there fails `soyeht-platform/tests/tcp_listeners.rs`, first run after the merge.
        self.assertTrue(self.can_break("apps/desktop/crates/soyeht-client/src/listen.rs", area="engine"))
        self.assertTrue(self.can_break(*self.DESKTOP_CHANGE, area="engine"))

    def test_every_path_the_engine_names_from_the_root_can_break_its_steps(self):
        hits = set(engine_paths_from_the_root())
        self.assertIn(("engine/soyeht-platform/tests/tcp_listeners.rs", "apps/desktop/crates"), hits)
        missed = {(source, target) for source, target in hits
                  if not all(self.can_break(path, area="engine") for path in git_files(target))}
        exempt = set(NOT_A_READ_OF_THIS_REPOSITORY)
        self.assertEqual(missed - exempt, set(), "a source reads a path: add the path to READ_BY_ENGINE_TESTS")
        self.assertEqual(exempt - missed, set(), "an exemption that nothing needs: delete its entry")
        self.assertTrue(all(reason.strip() for reason in NOT_A_READ_OF_THIS_REPOSITORY.values()))

    def test_a_literal_names_a_path_of_the_root_with_or_without_a_placeholder_before_it(self):
        tracked = files_and_folders(["LICENSE", "docs/adr/a.md", "engine/Cargo.toml"])
        for literal, expected in (
            ("docs/adr", "docs/adr"), ("docs/adr/{name}", "docs/adr"), ("{root}/docs/adr/a.md", "docs/adr/a.md"),
            ("{}/docs/", "docs"), ("{}/LICENSE", "LICENSE"), ("LICENSE", None), ("doc", None), ("{}/gone", None),
            ("{root}/engine/Cargo.toml", None), ("{root}", None), ("{a}/{b}", None), ("", None),
        ):
            with self.subTest(literal=literal):
                self.assertEqual(path_from_the_root(literal, tracked), expected)

    def test_one_path_that_reaches_the_engine_is_enough(self):
        for path in ("engine/soyeht-engine/src/terminal_capture.rs", "engine/Cargo.lock", "rust-toolchain.toml",
                     "contracts/protocol.json", "scripts/check_all.sh", "docs/contracts/prompts/a.md",
                     "apps/mac/SoyehtMac.xcodeproj/project.pbxproj", "a-path-nobody-knows"):
            with self.subTest(path=path):
                self.assertTrue(self.can_break(*self.DESKTOP_CHANGE, path))

    def test_a_vector_that_only_the_integration_tests_read_reaches_them(self):
        # The fast plan leaves those tests to the full tier, whose failure is the one being judged.
        readers = {"own-address": ("apps/desktop", "engine/soyeht-engine/tests")}
        self.assertTrue(self.can_break("contracts/vectors/own-address.json", area="engine", vector_readers=readers))

    def test_what_cannot_be_judged_can_break_the_step(self):
        for area in ("always", "swift", "e2e", "desktop", None):
            with self.subTest(area=area):
                self.assertTrue(self.can_break("docs/a.md", area=area))
        self.assertTrue(self.can_break("docs/a.md", packages=None))
        with mock.patch.object(gate_vectors, "readers", side_effect=OSError):
            self.assertTrue(gate_plan.can_break("engine", ["docs/a.md"], gate_plan.ROOT))

    def test_a_change_to_the_package_the_failing_step_builds_is_not_ruled_out(self):
        # A commit the watch blamed when two audio tests of `swift:test-shared` failed on a busy Mac. It
        # changes the package those tests are built from, so its paths prove nothing: no rule about paths
        # can tell that noise from a real failure, with the Swift areas judged or not.
        change = ["apps/shared/Sources/SoyehtClient/EngineClient.swift",
                  "apps/shared/Tests/SoyehtClientTests/PhoneConnectionTests.swift",
                  "contracts/swift/Sources/SoyehtProtocol/ClientPolicy.swift"]
        self.assertTrue(self.can_break(*change, area="swift"))
        self.assertIn("swift", plan(*change).areas)

    def test_no_engine_source_names_what_the_search_leaves_out(self):
        for source in (gate_plan.ROOT / "engine").glob("*/**/*"):
            if source.suffix in (".rs", ".toml") and "target" not in source.parts:
                text = source.read_text(errors="replace")
                for path in gate_plan.NOT_READ_BY_THE_ENGINE:
                    self.assertNotIn(path, text, f"{source} names {path}: take it out of NOT_READ_BY_THE_ENGINE")


class MainHealthTests(unittest.TestCase):
    def health(self, record):
        directory = Path(tempfile.mkdtemp())
        if record is not None:
            (directory / "latest.json").write_text(json.dumps(record))
        (directory / LIST_FILE).write_text(json.dumps({"sha": "a" * 40, "limit": 120, "functions": []}))
        return directory

    def test_a_red_main_is_a_warning(self):
        warning = gate_plan.main_health_warning(self.health(
            {"sha": "a" * 40, "result": "fail", "failed_step": "engine:test", "culprit": {"sha": "b" * 40}}))
        self.assertIn("main is RED", warning)
        self.assertIn("engine:test", warning)
        self.assertIn("b" * 12, warning)

    def test_a_host_failure_is_a_note_that_names_no_commit(self):
        note = gate_plan.main_health_warning(self.health(
            {"sha": "a" * 40, "result": "host", "failed_step": "engine:test"}))
        self.assertTrue(note.startswith("NOTE:"))
        self.assertIn("engine:test", note)
        self.assertIn("not a commit", note)

    def test_a_flaky_head_is_a_note(self):
        note = gate_plan.main_health_warning(self.health(
            {"sha": "c" * 40, "result": "flaky", "failed_step": "swift:test-shared"}))
        self.assertIn("main is FLAKY at " + "c" * 12, note)
        self.assertIn("swift:test-shared", note)
        self.assertNotIn("RED", note)

    def test_the_directory_is_the_environment_s_and_the_plan_reads_what_the_operator_writes(self):
        written = Path(tempfile.mkdtemp())
        (written / "latest.json").write_text(json.dumps(
            {"sha": "d" * 40, "result": "fail", "failed_step": "engine:test"}))
        with mock.patch.dict(os.environ, {gate_base.MAIN_HEALTH_DIR_ENV: str(written)}):
            self.assertEqual(gate_base.main_health_dir(gate_plan.ROOT), written.resolve())
            self.assertIn("main is RED", gate_plan.main_health_warning(gate_base.main_health_dir(gate_plan.ROOT)))

    def test_the_default_directory_is_the_main_checkouts_cache(self):
        with mock.patch.dict(os.environ):
            os.environ.pop(gate_base.MAIN_HEALTH_DIR_ENV, None)
            self.assertEqual(gate_base.main_health_dir(gate_plan.ROOT),
                             gate_base.main_checkout(gate_plan.ROOT) / ".cache/main-health")

    def test_the_fast_plan_prints_the_warning_of_the_environment_directory(self):
        written = Path(tempfile.mkdtemp())
        (written / "latest.json").write_text(json.dumps(
            {"sha": "e" * 40, "result": "fail", "failed_step": "engine:test", "culprit": {"sha": "f" * 40}}))
        files = written / "files"
        files.write_text("README.md\n")
        error = io.StringIO()
        with mock.patch.dict(os.environ, {gate_base.MAIN_HEALTH_DIR_ENV: str(written)}), \
                contextlib.redirect_stderr(error), contextlib.redirect_stdout(io.StringIO()):
            gate_plan.main(["--tier", "fast", "--files-from", str(files)])
        self.assertIn("WARNING: main is RED at " + "e" * 12, error.getvalue())

    def test_green_or_unrecorded_main_is_silent(self):
        self.assertIsNone(gate_plan.main_health_warning(self.health({"sha": "a", "result": "pass"})))
        self.assertIsNone(gate_plan.main_health_warning(self.health(None)))


if __name__ == "__main__":
    unittest.main()
