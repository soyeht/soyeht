#!/usr/bin/env python3
"""Fail when an Xcode project has a clashing id or a dangling build file, or when a synchronized
folder is bypassed.

Xcode reads `project.pbxproj` into a dictionary, so a second object with the id of an earlier
one silently replaces it. Two pull requests that each add a file by hand with the same id
leave one source file out of the build, and only the Mac app build in the full tier notices.
The same parse makes a `PBXBuildFile` whose `fileRef` names no object build nothing, silently.

The check reads the `objects` dictionary of every `apps/*/*.xcodeproj/project.pbxproj` and
fails on an object id defined more than once there, and on a `PBXBuildFile` whose `fileRef`
is not an object of that dictionary.

A project with file-system-synchronized folders (the Mac one, ADR 0222) takes its sources from
disk. There the check also fails on a Swift file listed by hand, which is what a badly resolved
merge leaves behind; on a membership exception, which takes a file out of the build with no
error; on a folder that is not in exactly one target, or a target that names as a folder
something that is not one; on a folder that does not exist; and on a
file in one that is not Swift, so that nothing but sources sits where Xcode builds whatever it
finds. A project that was converted must still have its folders, so a whole project file from
before fails too.

It exits 0 with a line `ok` otherwise.
"""

from __future__ import annotations

import re
import sys
from collections.abc import Iterator
from pathlib import Path
from typing import NamedTuple

PROJECTS = "apps/*/*.xcodeproj/project.pbxproj"

# The projects that take their sources from synchronized folders (ADR 0222), and the folders.
CONVERTED = {
    "apps/mac/SoyehtMac.xcodeproj/project.pbxproj": ("Sources", "PerformanceUITests"),
}
SYNCED = "PBXFileSystemSynchronizedRootGroup"
# A project nests a handful of levels; far past that the text is not one.
MAX_DEPTH = 100

# The old-style property list Xcode reads, in any layout: it writes some objects on one line.
TOKEN = re.compile(
    r'(?P<skip>\s+|//[^\n]*|/\*.*?\*/)|(?P<mark>[{}()=;,])'
    r'|"(?P<quoted>(?:[^"\\]|\\.)*)"|(?P<bare>[^\s{}()=;,"]+)',
    re.DOTALL,
)


class Token(NamedTuple):
    text: str
    line: int
    mark: str


class Field(NamedTuple):
    key: str
    line: int
    value: object


class Pairs(list):
    """The fields of a dictionary in order, so that `objects` keeps both of two objects with one
    id. Inside one object the last value of a key wins."""


class Entry(NamedTuple):
    """One object of the project."""

    object_id: str
    line: int
    fields: dict[str, Field]

    def get(self, key: str) -> object:
        field = self.fields.get(key)
        return field.value if field else None


class Unreadable(ValueError):
    """The text is not a property list; the message says where."""


def tokens(text: str) -> Iterator[Token]:
    position, line = 0, 1
    while position < len(text):
        match = TOKEN.match(text, position)
        if match is None:
            raise Unreadable(f"line {line}")
        kind = match.lastgroup
        if kind != "skip":
            yield Token(match.group(kind), line, match.group(kind) if kind == "mark" else "")
        line += match.group().count("\n")
        position = match.end()


def take(rest: Iterator[Token], mark: str | None = None) -> Token:
    token = next(rest, None)
    if token is None:
        raise Unreadable("the end of the file")
    if mark is not None and token.mark != mark:
        raise Unreadable(f"line {token.line}")
    return token


def value(first: Token, rest: Iterator[Token], depth: int = 0) -> object:
    """The string, list or dictionary that starts with `first`."""
    if depth > MAX_DEPTH:
        raise Unreadable(f"line {first.line}, which is nested too deeply")
    if first.mark == "{":
        pairs = Pairs()
        while (key := take(rest)).mark != "}":
            take(rest, "=")
            pairs.append(Field(key.text, key.line, value(take(rest), rest, depth + 1)))
            take(rest, ";")
        return pairs
    if first.mark == "(":
        items = []
        while (item := take(rest)).mark != ")":
            if item.mark != ",":
                items.append(value(item, rest, depth + 1))
        return items
    if first.mark:
        raise Unreadable(f"line {first.line}")
    return first.text


def objects(text: str) -> list[Entry]:
    """Every object of the project's `objects` dictionary."""
    rest = tokens(text)
    root = value(take(rest, "{"), rest)
    if (extra := next(rest, None)) is not None:
        raise Unreadable(f"line {extra.line}")
    return [
        Entry(item.key, item.line, {field.key: field for field in item.value})
        for top in root
        if top.key == "objects" and isinstance(top.value, Pairs)
        for item in top.value
        if isinstance(item.value, Pairs)
    ]


def folder_problems(name: str, entries: list[Entry], base: Path) -> list[str]:
    """What bypasses the synchronized folders of one project, whose paths start at `base`."""
    folders = [entry for entry in entries if entry.get("isa") == SYNCED]
    paths = [str(folder.get("path") or "") for folder in folders]
    found = [
        f"{name}: {path} is not a synchronized folder, and this project takes its sources "
        "from it (ADR 0222): take the converted project file and re-apply your own edits"
        for path in CONVERTED.get(name, ())
        if path not in paths
    ]
    folder_ids = [folder.object_id for folder in folders]
    targeted = []
    for entry in entries:
        groups = entry.fields.get("fileSystemSynchronizedGroups")
        if entry.get("isa") != "PBXNativeTarget" or groups is None:
            continue
        for object_id in groups.value if isinstance(groups.value, list) else [groups.value]:
            if object_id in folder_ids:
                targeted.append(object_id)
            else:
                found.append(
                    f"{name}:{groups.line}: {entry.object_id} names {object_id} in "
                    "`fileSystemSynchronizedGroups`, which is not a synchronized folder"
                )
    if not folders:
        return found
    for entry in entries:
        isa, path = str(entry.get("isa")), str(entry.get("path"))
        if isa == "PBXFileReference" and path.endswith(".swift"):
            found.append(
                f"{name}:{entry.line}: {entry.object_id} lists {path} by hand; a Swift source "
                f"of this project belongs in a synchronized folder ({', '.join(paths)}), "
                "where it needs no entry"
            )
        elif isa.startswith("PBXFileSystemSynchronized") and isa.endswith("ExceptionSet"):
            found.append(
                f"{name}:{entry.line}: {entry.object_id} is a membership exception; a file "
                "that a target must not build goes outside the synchronized folders"
            )
    for folder, path in zip(folders, paths):
        exceptions = folder.fields.get("exceptions")
        if exceptions and exceptions.value:
            found.append(
                f"{name}:{exceptions.line}: the synchronized folder {path} has membership "
                "exceptions, which leave files out of the build with no error"
            )
        uses = targeted.count(folder.object_id)
        if uses != 1:
            found.append(
                f"{name}:{folder.line}: the synchronized folder {path} is in {uses} targets "
                "(`fileSystemSynchronizedGroups`), not exactly one"
            )
        directory = base / path
        if not path or not directory.is_dir():
            found.append(f"{name}:{folder.line}: no folder {path} to synchronize")
            continue
        found.extend(
            f"{name}: {(Path(name).parents[1] / file.relative_to(base)).as_posix()} is not a "
            f"Swift file, and the synchronized folder {path} holds Swift files only: delete it "
            "or move it out of the folder"
            for file in sorted(directory.rglob("*"))
            if file.is_file()
            and file.suffix != ".swift"
            # The Finder writes `.DS_Store` into a folder it opens, and Xcode 27.3 leaves it
            # out of the product. It copies every other hidden file (`.gitkeep`, a swap file).
            and file.name != ".DS_Store"
        )
    return found


def project_problems(name: str, text: str, base: Path) -> list[str]:
    """The problems of one project, whose group paths start at the directory `base`."""
    try:
        entries = objects(text)
    except Unreadable as where:
        return [f"{name}: not a readable project file, at {where}"]
    lines: dict[str, list[int]] = {}
    for entry in entries:
        lines.setdefault(entry.object_id, []).append(entry.line)
    found = [
        f"{name}: {object_id} is defined {len(numbers)} times, on lines "
        f"{', '.join(str(number) for number in numbers)}"
        for object_id, numbers in sorted(lines.items())
        if len(numbers) > 1
    ]
    for entry in entries:
        reference = entry.fields.get("fileRef")
        if entry.get("isa") != "PBXBuildFile" or reference is None:
            continue
        if not isinstance(reference.value, str):
            found.append(
                f"{name}:{reference.line}: {entry.object_id} has a fileRef that is not one id"
            )
        elif reference.value not in lines:
            found.append(
                f"{name}:{entry.line}: {entry.object_id} builds {reference.value}, "
                "which is not an object"
            )
    return found + folder_problems(name, entries, base)


def problems(root: Path) -> list[str]:
    """Every problem of the Xcode projects of the repository at `root`."""
    return [
        problem
        for path in sorted(root.glob(PROJECTS))
        for problem in project_problems(
            path.relative_to(root).as_posix(),
            path.read_text(encoding="utf-8"),
            path.parents[1],
        )
    ]


def main() -> int:
    root = Path(__file__).resolve().parents[1]
    found = problems(root)
    for problem in found:
        print(problem, file=sys.stderr)
    if found:
        return 1
    print("ok")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
