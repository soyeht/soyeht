"""The rule for the engine code that differs on macOS (`gate_plan.MACOS_ENGINE`) names every such place."""

from __future__ import annotations

import re
import unittest
from pathlib import Path

import gate_plan
from test_gate_plan import tracked_files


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


if __name__ == "__main__":
    unittest.main()
