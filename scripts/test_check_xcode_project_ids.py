"""Regression tests for the Xcode project id check."""

from __future__ import annotations

import tempfile
import unittest
from pathlib import Path

from check_xcode_project_ids import SYNCED, problems, scan

ROOT = Path(__file__).resolve().parents[1]

FOLDER = "DDDDDDDDDDDDDDDDDDDDDDDD"
BUILD = "AAAAAAAAAAAAAAAAAAAAAAAA"
FILE = "BBBBBBBBBBBBBBBBBBBBBBBB"
MISSING = "CCCCCCCCCCCCCCCCCCCCCCCC"

PROJECT = """
// !$*UTF8*$!
{
	"objectVersion" = "60";
	"objects" = {
		"AAAAAAAAAAAAAAAAAAAAAAAA" = {
			"isa" = "PBXBuildFile";
			"fileRef" = "BBBBBBBBBBBBBBBBBBBBBBBB";
		};
		"BBBBBBBBBBBBBBBBBBBBBBBB" = {
			"isa" = "PBXFileReference";
			"path" = "A.swift";
		};
	};
	"rootObject" = "BBBBBBBBBBBBBBBBBBBBBBBB";
}
"""

SYNCED_PROJECT = f"""
// !$*UTF8*$!
{{
	"objectVersion" = "77";
	"objects" = {{
		"{FOLDER}" = {{
			"isa" = "{SYNCED}";
			"path" = "Sources";
			"sourceTree" = "<group>";
		}};
	}};
	"rootObject" = "{FOLDER}";
}}
"""


class XcodeProjectIdTests(unittest.TestCase):
    def check(self, text: str, files: tuple[str, ...] = ()) -> list[str]:
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "apps/mac/App.xcodeproj/project.pbxproj"
            path.parent.mkdir(parents=True)
            path.write_text(text, encoding="utf-8")
            for file in files:
                target = Path(directory) / "apps/mac" / file
                target.parent.mkdir(parents=True, exist_ok=True)
                target.write_text("", encoding="utf-8")
            return problems(Path(directory))

    def test_accepts_unique_ids_and_resolved_file_references(self) -> None:
        self.assertEqual(self.check(PROJECT), [])

    def test_accepts_an_unquoted_key_with_a_comment(self) -> None:
        text = PROJECT.replace(
            f'\t\t"{FILE}" = {{', f"\t\t{FILE} /* A.swift */ = {{"
        )
        self.assertEqual(self.check(text), [])

    def test_rejects_an_object_id_defined_twice(self) -> None:
        duplicate = (
            f'\t\t"{FILE}" = {{\n'
            '\t\t\t"isa" = "PBXFileReference";\n'
            '\t\t\t"path" = "B.swift";\n'
            "\t\t};\n"
        )
        text = PROJECT.replace('\t};\n\t"rootObject"', duplicate + '\t};\n\t"rootObject"')
        found = self.check(text)
        self.assertEqual(len(found), 1)
        self.assertIn(FILE, found[0])
        self.assertIn("lines 10, 14", found[0])

    def test_rejects_a_file_reference_that_is_not_an_object(self) -> None:
        text = PROJECT.replace(f'"fileRef" = "{FILE}"', f'"fileRef" = "{MISSING}"')
        found = self.check(text)
        self.assertEqual(len(found), 1)
        self.assertIn(BUILD, found[0])
        self.assertIn(MISSING, found[0])
        self.assertIn("which is not an object", found[0])

    def test_accepts_swift_and_hidden_files_in_a_synchronized_folder(self) -> None:
        files = ("Sources/A.swift", "Sources/Web/B.swift", "Sources/.DS_Store")
        self.assertEqual(self.check(SYNCED_PROJECT, files), [])

    def test_rejects_a_swift_file_listed_by_hand_beside_a_synchronized_folder(self) -> None:
        listed = (
            f'\t\t"{FILE}" = {{\n'
            '\t\t\t"isa" = "PBXFileReference";\n'
            '\t\t\t"path" = "A.swift";\n'
            "\t\t};\n"
        )
        text = SYNCED_PROJECT.replace('\t};\n\t"rootObject"', listed + '\t};\n\t"rootObject"')
        found = self.check(text, ("Sources/A.swift",))
        self.assertEqual(len(found), 1)
        self.assertIn("lists A.swift by hand", found[0])

    def test_rejects_what_a_synchronized_folder_would_ship(self) -> None:
        found = self.check(SYNCED_PROJECT, ("Sources/A.swift", "Sources/Web/A.swift.orig"))
        self.assertEqual(len(found), 1)
        self.assertIn("Sources/Web/A.swift.orig is not a Swift file", found[0])

    def test_rejects_a_synchronized_folder_that_does_not_exist(self) -> None:
        found = self.check(SYNCED_PROJECT)
        self.assertEqual(len(found), 1)
        self.assertIn("no folder Sources", found[0])

    def test_the_mac_app_takes_its_sources_by_folder(self) -> None:
        # A merge resolved with a whole old project file would bring the hand-written lists back.
        project = ROOT / "apps/mac/SoyehtMac.xcodeproj/project.pbxproj"
        text = project.read_text(encoding="utf-8")
        folders = [entry for entry in scan(text)[1] if entry.isa == SYNCED]
        self.assertEqual(
            sorted(entry.path for entry in folders), ["PerformanceUITests", "Sources"]
        )
        for entry in folders:
            self.assertIn(f'"fileSystemSynchronizedGroups" = ( "{entry.object_id}", );', text)
        self.assertEqual(problems(ROOT), [])


if __name__ == "__main__":
    unittest.main()
