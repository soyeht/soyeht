"""The plan's table of the Swift code (`gate_plan.APPLE_AREAS`) against what the packages and projects say."""

from __future__ import annotations

import re
import subprocess
import unittest

import gate_plan
from gate_plan import make_plan

ROOT = gate_plan.ROOT
SHARED = "apps/shared/"
PHONE_PROJECT = "apps/ios/SoyehtPhone.xcodeproj/project.pbxproj"
ALL_APPLE = {"swift", "swift_client", "swift_vectors", "swift_format", "watch_app", "dictation", "mac_app", "ios_app"}


def areas(*files: str) -> set[str]:
    return set(make_plan(list(files), [], set(), vector_readers={}).areas) - {"always"}


def package_targets() -> dict[str, str]:
    """{name: its text} of the targets of the shared package."""
    text = (ROOT / SHARED / "Package.swift").read_text()
    blocks = re.split(r"\.(?:target|executableTarget|testTarget)\(", text.split("  targets: [", 1)[1])[1:]
    return {re.search(r'name: "(\w+)"', block)[1]: block for block in blocks}


def project_objects() -> dict[str, str]:
    """{id: its text} of the objects of the iPhone project."""
    return dict(re.findall(r'(?m)^\t\t"(\w+)" = \{\n(.*?)^\t\t\};', (ROOT / PHONE_PROJECT).read_text(), re.DOTALL | re.MULTILINE))


def carried(target: str) -> set[str]:
    """The files of the repository that the build phases of a target of the iPhone project name."""
    objects = project_objects()
    build = next(text for text in objects.values() if '"PBXNativeTarget"' in text and f'"name" = "{target}"' in text)
    phases = re.findall(r'"(\w+)"', re.search(r'"buildPhases" = \((.*?)\)', build, re.DOTALL)[1])
    entries = [one for phase in phases for one in re.findall(r'"(\w+)"', re.search(r'"files" = \((.*?)\)', objects[phase], re.DOTALL)[1])]
    references = [objects[found[1]] for one in entries if (found := re.search(r'"fileRef" = "(\w+)"', objects[one]))]
    paths = [re.search(r'"path" = "([^"]*)"', text)[1] for text in references if '"BUILT_PRODUCTS_DIR"' not in text]
    found = set()
    for path in paths:  # relative to a group of the project; StopIteration: a group that is not named here
        place = next(place for folder in ("apps/ios", "apps/ios/Sources", "apps/mac/Resources/Fonts")
                     if (place := (ROOT / folder / path).resolve()).exists())
        found.add(str(place.relative_to(ROOT.resolve())))
    return found


def watch_targets() -> set[str]:
    """The targets check_watchos.sh builds, and those of the package that they depend on."""
    targets = package_targets()
    found = set(re.search(r"for target in ([\w ]+); do", (ROOT / "scripts/check_watchos.sh").read_text())[1].split())
    while grown := {name for name in targets if any(f'"{name}"' in targets[one] for one in found)} - found:
        found |= grown
    return found


class AppleAreaTests(unittest.TestCase):
    def test_each_directory_selects_what_is_built_from_it(self):
        for path, expected in (
            ("apps/shared/Sources/SoyehtClient/A.swift", ALL_APPLE - {"watch_app"}),
            ("apps/shared/Tests/SoyehtClientTests/A.swift", ALL_APPLE - {"watch_app"}),
            ("apps/shared/Sources/SoyehtVoice/A.swift", ALL_APPLE),
            ("contracts/swift/Sources/SoyehtProtocol/A.swift", ALL_APPLE - {"swift_format"}),
            ("apps/dictation/Sources/SoyehtDictation/A.swift", {"swift_format", "dictation", "mac_app", "ios_app"}),
            ("apps/mac/Sources/A.swift", {"swift_format", "mac_app"}),
            ("apps/ios/Sources/A.swift", {"swift", "swift_format", "ios_app"}),
            ("apps/ios/Sources/Watch/A.swift", {"swift", "swift_format", "watch_app", "ios_app"}),
            ("apps/shared/README.md", set()),
        ):
            with self.subTest(path=path):
                self.assertEqual(areas(path), expected)

    def test_every_input_of_the_watch_build_selects_it(self):
        targets = watch_targets()
        self.assertLessEqual({"SoyehtTheme", "SoyehtAvatarRaster"}, targets)  # one named, one a dependency
        self.assertNotIn("SoyehtClient", targets)
        inputs = [f"{SHARED}Sources/{target}/A.swift" for target in targets]
        files = carried("SoyehtWatch")
        self.assertLessEqual({"apps/ios/Sources/Watch/SoyehtWatchApp.swift", "apps/ios/Resources/Assets.xcassets", "NOTICE"}, files)
        inputs += [f"{path}/a" if (ROOT / path).is_dir() else path for path in files]
        inputs += re.findall(r'"INFOPLIST_FILE" = "(Watch[^"]*)"', (ROOT / PHONE_PROJECT).read_text()) and ["apps/ios/WatchInfo.plist"]
        # Xcode resolves every package of the project before it builds a target of it.
        packages = re.findall(r'"relativePath" = "\.\./(\w+)"', (ROOT / PHONE_PROJECT).read_text())
        self.assertEqual(sorted(packages), ["dictation", "shared"])
        inputs += [f"apps/{package}/Package.swift" for package in packages]
        inputs += [PHONE_PROJECT, f"{SHARED}Package.resolved", "contracts/swift/Package.swift"]
        self.assertGreater(len(inputs), 12)
        for path in inputs:
            with self.subTest(path=path):
                self.assertIn("watch_app", areas(path))

    def test_every_file_the_iphone_app_carries_selects_its_build(self):
        files = carried("SoyehtPhone")
        self.assertLessEqual({"LICENSE", "NOTICE", "apps/mac/Resources/Fonts/Newsreader.ttf"}, files)
        for path in files:
            with self.subTest(path=path):
                self.assertIn("ios_app", areas(f"{path}/a" if (ROOT / path).is_dir() else path))

    def test_what_the_swift_tests_read_of_the_apps_selects_them(self):
        literals = subprocess.run(["git", "grep", "-hoE", r'"(apps/(mac|ios|dictation)|mac|ios)/[A-Za-z/]+"', "--", SHARED + "Tests"],
                                  cwd=ROOT, capture_output=True, text=True).stdout.replace('"', "").split()
        read = {path for one in literals for path in [one if one.startswith("apps/") else f"apps/{one}"] if (ROOT / path).is_dir()}
        self.assertLessEqual({"apps/ios/Sources", "apps/mac/Resources/Fonts"}, read, "the scan found less than it should; fix the scan")
        for path in read:
            with self.subTest(path=path):
                self.assertIn("swift", areas(f"{path}/a"), "a Swift test reads it: add it to CROSS_READS")


if __name__ == "__main__":
    unittest.main()
