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
merge leaves behind and which builds the file twice; on a synchronized folder that does not
exist; and on a file in one that is not Swift, because Xcode ships whatever the folder holds.

It exits 0 with a line `ok` otherwise.
"""

from __future__ import annotations

import re
import sys
from pathlib import Path
from typing import NamedTuple

PROJECTS = "apps/*/*.xcodeproj/project.pbxproj"

ID = r"[0-9A-Fa-f]{24}"
OBJECTS = re.compile(r'^\s*"?objects"?\s*=\s*\{\s*$')
# `"<id>" = {`, `<id> /* Name */ = {`, or the quoted form of the second.
ENTRY = re.compile(rf'^\s*(?:"({ID})"|({ID}))\s*(?:/\*.*?\*/\s*)?=\s*\{{\s*$')
ISA = re.compile(r'^\s*"?isa"?\s*=\s*"?([A-Za-z]+)"?\s*;')
FILE_REF = re.compile(rf'^\s*"?fileRef"?\s*=\s*"?({ID})"?\s*;')
PATH = re.compile(r'^\s*"?path"?\s*=\s*(?:"([^"]*)"|([^\s";]+))\s*;')
COMMENT = re.compile(r"/\*.*?\*/")
SYNCED = "PBXFileSystemSynchronizedRootGroup"


class Entry(NamedTuple):
    """One object of the project, with the fields the check reads."""

    object_id: str
    line: int
    isa: str | None = None
    file_ref: str | None = None
    path: str | None = None


def depth_change(line: str) -> int:
    """The net brace depth a line adds, with its `/* ... */` comments left out."""
    code = COMMENT.sub("", line)
    return code.count("{") - code.count("}")


def scan(text: str) -> tuple[dict[str, list[int]], list[Entry]]:
    """Return each object id with its line numbers, and each object."""
    keys: dict[str, list[int]] = {}
    entries: list[Entry] = []
    depth = 0
    inside = False
    open_depth = 0
    current: Entry | None = None
    for number, line in enumerate(text.splitlines(), 1):
        if not inside:
            if OBJECTS.match(line):
                inside = True
                open_depth = depth + 1
            depth += depth_change(line)
            continue
        if current is None:
            match = ENTRY.match(line) if depth == open_depth else None
            if match:
                object_id = match.group(1) or match.group(2)
                current = Entry(object_id, number)
                keys.setdefault(object_id, []).append(number)
        else:
            match = ISA.match(line)
            if match:
                current = current._replace(isa=match.group(1))
            match = FILE_REF.match(line)
            if match:
                current = current._replace(file_ref=match.group(1))
            match = PATH.match(line)
            if match and depth == open_depth + 1:
                current = current._replace(path=match.group(1) or match.group(2))
        depth += depth_change(line)
        if current is not None and depth == open_depth:
            entries.append(current)
            current = None
        if depth < open_depth:
            break
    return keys, entries


def folder_problems(name: str, entries: list[Entry], base: Path) -> list[str]:
    """What bypasses the synchronized folders of one project, whose paths start at `base`."""
    folders = [entry for entry in entries if entry.isa == SYNCED]
    if not folders:
        return []
    found = [
        f"{name}:{entry.line}: {entry.object_id} lists {entry.path} by hand; the sources of "
        "this project join by folder, so delete the entry"
        for entry in entries
        if entry.isa == "PBXFileReference" and (entry.path or "").endswith(".swift")
    ]
    for folder in folders:
        directory = base / (folder.path or "")
        if not folder.path or not directory.is_dir():
            found.append(f"{name}:{folder.line}: no folder {folder.path} to synchronize")
            continue
        found.extend(
            f"{name}: {file.relative_to(base).as_posix()} is not a Swift file, and Xcode "
            f"ships whatever the synchronized folder {folder.path} holds"
            for file in sorted(directory.rglob("*"))
            if file.is_file()
            and file.suffix != ".swift"
            # Xcode leaves hidden files out (`.DS_Store`).
            and not any(part.startswith(".") for part in file.relative_to(directory).parts)
        )
    return found


def project_problems(name: str, text: str, base: Path) -> list[str]:
    """The problems of one project, whose group paths start at the directory `base`."""
    keys, entries = scan(text)
    found = [
        f"{name}: {object_id} is defined {len(lines)} times, on lines "
        f"{', '.join(str(line) for line in lines)}"
        for object_id, lines in sorted(keys.items())
        if len(lines) > 1
    ]
    for entry in entries:
        if entry.isa == "PBXBuildFile" and entry.file_ref and entry.file_ref not in keys:
            found.append(
                f"{name}:{entry.line}: {entry.object_id} builds {entry.file_ref}, "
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
