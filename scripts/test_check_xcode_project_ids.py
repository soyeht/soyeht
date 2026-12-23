"""Regression tests for the Xcode project id check."""

from __future__ import annotations

import tempfile
import unittest
from pathlib import Path

from check_xcode_project_ids import SYNCED, problems

ROOT = Path(__file__).resolve().parents[1]

FOLDER = "DDDDDDDDDDDDDDDDDDDDDDDD"
TARGET = "EEEEEEEEEEEEEEEEEEEEEEEE"
MAC = "apps/mac/SoyehtMac.xcodeproj/project.pbxproj"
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
		{TARGET} /* App */ = {{
			isa = PBXNativeTarget;
			fileSystemSynchronizedGroups = (
				{FOLDER} /* Sources */,
			);
		}};
	}};
	"rootObject" = "{TARGET}";
}}
"""

# The form Xcode itself writes for some objects: a whole object on one line.
BY_HAND = f'{FILE} /* A.swift */ = {{isa = PBXFileReference; path = A.swift; }};'
EXCEPTION = f"{MISSING} = {{isa = PBXFileSystemSynchronizedBuildFileExceptionSet; }};"


def with_objects(text: str, *lines: str) -> str:
    """`text` with each of `lines` added to its objects, one line each."""
    added = "".join(f"\t\t{line}\n" for line in lines)
    return text.replace('\t};\n\t"rootObject"', added + '\t};\n\t"rootObject"')


class XcodeProjectIdTests(unittest.TestCase):
    def check(
        self,
        text: str,
        files: tuple[str, ...] = (),
        project: str = "apps/mac/App.xcodeproj/project.pbxproj",
    ) -> list[str]:
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / project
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

    def one_problem(self, text: str, files: tuple[str, ...] = ("Sources/A.swift",)) -> str:
        found = self.check(text, files)
        self.assertEqual(len(found), 1, found)
        return found[0]

    def test_reads_an_object_written_on_one_line(self) -> None:
        twice = self.one_problem(with_objects(PROJECT, BY_HAND), ())
        self.assertIn(f"{FILE} is defined 2 times", twice)
        dangling = f"{TARGET} = {{isa = PBXBuildFile; fileRef = {MISSING} /* B.swift */; }};"
        self.assertIn("which is not an object", self.one_problem(with_objects(PROJECT, dangling), ()))

    def test_reads_strings_with_escaped_quotes_and_braces(self) -> None:
        script = f'{MISSING} = {{isa = PBXShellScriptBuildPhase; shellScript = "\\"}} ${{X}} {{ (;"; }};'
        self.assertEqual(self.check(with_objects(PROJECT, script)), [])
        # What follows the string is still read.
        found = self.one_problem(with_objects(PROJECT, script, BY_HAND), ())
        self.assertIn(f"{FILE} is defined 2 times", found)

    def test_rejects_a_file_reference_that_is_a_list(self) -> None:
        text = PROJECT.replace(f'"fileRef" = "{FILE}"', f'"fileRef" = ({FILE}, {MISSING})')
        found = self.one_problem(text, ())
        self.assertIn(f"project.pbxproj:8: {BUILD} has a fileRef that is not one id", found)

    def test_accepts_swift_files_and_the_finder_file_in_a_synchronized_folder(self) -> None:
        files = ("Sources/A.swift", "Sources/Web/B.swift", "Sources/.DS_Store")
        self.assertEqual(self.check(SYNCED_PROJECT, files), [])

    def test_rejects_a_swift_file_listed_by_hand_beside_a_synchronized_folder(self) -> None:
        found = self.one_problem(with_objects(SYNCED_PROJECT, BY_HAND))
        self.assertIn("lists A.swift by hand", found)
        self.assertIn("belongs in a synchronized folder (Sources)", found)
        lines = (
            f"{FILE} = {{\n\t\t\tisa = PBXFileReference;\n"
            "\t\t\tpath = Web/A.swift;\n\t\t};"
        )
        found = self.one_problem(with_objects(SYNCED_PROJECT, lines))
        self.assertIn("lists Web/A.swift by hand", found)

    def test_accepts_an_empty_list_of_membership_exceptions(self) -> None:
        key = '"path" = "Sources";\n\t\t\texceptions = ();'
        text = SYNCED_PROJECT.replace('"path" = "Sources";', key)
        self.assertEqual(self.check(text, ("Sources/A.swift",)), [])

    def test_rejects_a_target_that_names_something_else_as_a_folder(self) -> None:
        group = f"{MISSING} = {{isa = PBXGroup; name = Products; }};"
        named = SYNCED_PROJECT.replace("Sources */,", f"Sources */, {MISSING},")
        for text in (named, with_objects(named, group)):
            found = self.one_problem(text)
            self.assertIn(f"{TARGET} names {MISSING}", found)
            self.assertIn("is not a synchronized folder", found)
        lone = f"{TARGET} = {{isa = PBXNativeTarget; fileSystemSynchronizedGroups = ({MISSING}); }};"
        self.assertIn(f"names {MISSING}", self.one_problem(with_objects(PROJECT, lone), ()))

    def test_rejects_a_membership_exception(self) -> None:
        found = self.one_problem(with_objects(SYNCED_PROJECT, EXCEPTION))
        self.assertIn(f"{MISSING} is a membership exception", found)
        key = f'"path" = "Sources";\n\t\t\texceptions = ({MISSING}, );'
        found = self.one_problem(SYNCED_PROJECT.replace('"path" = "Sources";', key))
        self.assertIn(":9: the synchronized folder Sources has membership exceptions", found)

    def test_rejects_a_synchronized_folder_that_is_not_in_exactly_one_target(self) -> None:
        lost = SYNCED_PROJECT.replace(f"{FOLDER} /* Sources */,", "")
        self.assertIn("Sources is in 0 targets", self.one_problem(lost))
        second = (
            f"{MISSING} = {{isa = PBXNativeTarget; "
            f"fileSystemSynchronizedGroups = ({FOLDER}, ); }};"
        )
        found = self.one_problem(with_objects(SYNCED_PROJECT, second))
        self.assertIn("Sources is in 2 targets", found)

    def test_rejects_what_a_synchronized_folder_must_not_hold(self) -> None:
        for stray in ("Sources/Web/A.swift.orig", "Sources/.notes"):
            found = self.one_problem(SYNCED_PROJECT, ("Sources/A.swift", stray))
            self.assertIn(f": apps/mac/{stray} is not a Swift file", found)
            self.assertTrue(found.endswith("delete it or move it out of the folder"), found)

    def test_rejects_a_synchronized_folder_that_does_not_exist(self) -> None:
        self.assertIn("no folder Sources", self.one_problem(SYNCED_PROJECT, ()))

    def test_rejects_a_mac_project_from_before_the_folders(self) -> None:
        # What a merge resolved with a whole old project file brings back.
        found = self.check(PROJECT, project=MAC)
        self.assertEqual(len(found), 2, found)
        for folder, problem in zip(("Sources", "PerformanceUITests"), found):
            self.assertIn(f"{folder} is not a synchronized folder", problem)

    def test_accepts_the_repository_s_projects(self) -> None:
        self.assertEqual(problems(ROOT), [])

    def test_says_where_a_project_cannot_be_read(self) -> None:
        for text, where in (
            (PROJECT.replace('"A.swift";', '"A.swift"'), "at line 13"),
            (PROJECT.split('"rootObject"')[0], "at the end of the file"),
            (PROJECT + "} garbage", "at line 17"),
            ('{ objects = "unterminated', "at line 1"),
            ("{ objects = " + "(" * 2000, "at line 1, which is nested too deeply"),
        ):
            found = self.one_problem(text, ())
            self.assertIn(f"project.pbxproj: not a readable project file, {where}", found)


if __name__ == "__main__":
    unittest.main()
