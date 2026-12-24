#!/usr/bin/env python3
"""Keep every question of the Mac app on the one path that never holds Quit.

AppKit refuses Quit, without a word, while a window has a sheet or an alert that holds it, and
both AppKit and SwiftUI make one hold it unless told otherwise. The app tells them in one file,
`SheetQuit.swift`: `appSheet` presents every sheet, `questionsNeverHoldQuit` at the root of every
scene covers each SwiftUI `.alert` and `.confirmationDialog` under it, and a file panel run
app-modally goes through `runModalLettingQuit`. This check fails on a question presented any other
way, on a scene without the root rule, on a view tree hosted apart (it inherits no rule), on the
quit setting written anywhere else, and on a SwiftUI file panel (`.fileImporter`, `.fileExporter`,
`.fileMover`, which take no rule from the app) beyond the ones listed in `FILE_PANELS`.

The rules rest on how AppKit and SwiftUI behave on macOS 27.2.1 (build 26B131), read from the
system's disassembly and not all of it seen on a screen: SwiftUI writes the quit setting on what it
presents, and AppKit's open panel answers that it never holds Quit. After a new major macOS, press
Cmd-Q under each kind of question again; where one holds it, fix `SheetQuit.swift`, or run that
panel with `runModalLettingQuit`, before touching the lists here.

Known limits: scenes and root rules are compared by count, not matched one to one, and a question
chained after another modifier that follows the root rule is not seen.
"""

from __future__ import annotations

import pathlib
import re
import sys

from check_dead_public_swift import code_only, swift_files

SOURCES = ("apps/mac/Sources", "apps/shared/Sources", "apps/dictation/Sources")
HOME = "apps/shared/Sources/SoyehtClient/SheetQuit.swift"

RULES = (
    (re.compile(r"\.sheet\s*[({]"), "present a sheet with appSheet"),
    (
        re.compile(r"\bbeginSheet\w*|\bbeginCriticalSheet\b|\bNSAlert\b|\brunModalSession\b"),
        "ask with SwiftUI's .alert, .confirmationDialog or appSheet: AppKit's own holds Quit",
    ),
    (re.compile(r"\brunModal\b"), "run a file panel with runModalLettingQuit"),
    (
        re.compile(r"\bNSHosting(?:View|Controller|SceneRepresentation)\b"),
        "a view tree hosted apart does not inherit the root's quit rule",
    ),
    (
        re.compile(r"\w*PreventsAppTermination\b|\bpreventsApplicationTerminationWhenModal\b"),
        "the quit rule is written in SheetQuit.swift only",
    ),
)
FILE_PANEL = re.compile(r"\.(?:fileImporter|fileExporter|fileMover)\b")
# Each file named here may hold one SwiftUI file panel. Both open a file, and AppKit's open panel
# never holds Quit; a saving or moving panel would need its own proof.
FILE_PANELS = {
    "apps/shared/Sources/SoyehtClient/AgentComposerAttachmentViews.swift": "attaches a file",
    "apps/shared/Sources/SoyehtClient/AvatarSettingsSections.swift": "chooses an avatar image",
}
SCENE = re.compile(
    r"\b(?:Window|WindowGroup|Settings|MenuBarExtra|DocumentGroup|UtilityWindow)\s*[({]"
)
ROOT_RULE = re.compile(r"\.questionsNeverHoldQuit\(\)")
# A question chained after the root rule is outside it.
OUTSIDE = re.compile(r"\.questionsNeverHoldQuit\(\)\s*\.(?:alert|confirmationDialog|modifier)\b")


def line_of(source: str, offset: int) -> int:
    return source.count("\n", 0, offset) + 1


def violations(files: dict[str, str], home: str = HOME) -> list[str]:
    found: list[str] = []
    scenes: list[str] = []
    rules = 0
    for path, source in sorted(files.items()):
        if path == home:
            continue
        code = code_only(source)
        for pattern, reason in RULES:
            for match in pattern.finditer(code):
                found.append(f"{path}:{line_of(code, match.start())}: {reason}")
        for match in list(FILE_PANEL.finditer(code))[1 if path in FILE_PANELS else 0 :]:
            found.append(
                f"{path}:{line_of(code, match.start())}: a SwiftUI file panel takes no quit rule: "
                "prove it lets Quit through and list the file in FILE_PANELS"
            )
        for match in OUTSIDE.finditer(code):
            found.append(
                f"{path}:{line_of(code, match.start())}: a question after questionsNeverHoldQuit "
                "is outside it: apply the rule last"
            )
        if path.startswith("apps/mac/"):
            scenes += [f"{path}:{line_of(code, m.start())}" for m in SCENE.finditer(code)]
            rules += len(ROOT_RULE.findall(code))
    if len(scenes) > rules:
        found.append(
            f"{', '.join(scenes)}: {len(scenes)} scene(s) and {rules} questionsNeverHoldQuit(): "
            "apply it to the root content of every scene"
        )
    return found


def repository_files() -> dict[str, str]:
    repo = pathlib.Path(__file__).resolve().parent.parent
    return {
        str(path.relative_to(repo)): path.read_text(encoding="utf-8")
        for source in SOURCES
        for path in swift_files(repo, source)
    }


def main() -> int:
    problems = violations(repository_files())
    if problems:
        print("\n".join(problems), file=sys.stderr)
    return 1 if problems else 0


if __name__ == "__main__":
    raise SystemExit(main())
