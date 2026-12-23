#!/usr/bin/env python3
"""A text field of the Mac app keeps this computer's paths out of another machine's text.

A file dropped or pasted into a SwiftUI field arrives as its path. On a window of another
machine that path means nothing there, or names a different file (contract 22, section 7), so
every `TextField`, `TextEditor`, `SecureField` and `.searchable` of `apps/mac/Sources` and
`apps/shared/Sources` carries `.keepsHostPathsOut(of: <its own binding>, for: <client>)` in its
modifier chain. An AppKit text field (`NSTextField`, `NSSearchField` and their kin, made or
derived from, labels aside) takes no modifier, so each one fails. A field that never belongs to a
machine's surface has an entry in `scripts/mac_path_fields_allowlist.json`: its file, its binding
(the class, for an AppKit one), how many fields of the file that covers and why. An entry that no
longer matches that many fields fails.
"""

from __future__ import annotations

import json
import re
import sys
from collections.abc import Iterator
from pathlib import Path

from check_dead_public_swift import code_only, swift_files
from check_swallowed_errors import skip_balanced


SOURCES = ("apps/mac/Sources", "apps/shared/Sources")
ALLOWLIST = "scripts/mac_path_fields_allowlist.json"
GUARD = "keepsHostPathsOut"
FIELD = re.compile(r"(?<!\w)(TextField|TextEditor|SecureField)\b(?=\s*[({])|\.\s*(searchable)\b(?=\s*\()")
APPKIT_CLASS = r"(NSTextField|NSSecureTextField|NSSearchField|NSComboBox|NSTokenField)\b"
APPKIT = re.compile(rf"(?<![\w.]){APPKIT_CLASS}(?=\s*\()|\bclass\s+\w+\s*:\s*{APPKIT_CLASS}")
# `NSTextField(labelWithString:)` and the others that make words to read, not to type in.
APPKIT_LABEL = re.compile(r"\s*\(\s*(?:labelWith|wrappingLabelWith)")
# What may stand between the parts of one expression: blanks and conditional compilation lines.
GAP = re.compile(r"(?:\s|#(?:if|elseif|else|endif)\b[^\n]*)*")
MODIFIER = re.compile(r"\.\s*(\w+)")
CLOSURE_LABEL = re.compile(r"\w+\s*:\s*(?=\{)")


def gap_end(code: str, index: int) -> int:
    return GAP.match(code, index).end()


def call_end(code: str, index: int) -> tuple[str, int]:
    """The arguments of the call whose name ends at `index`, and the offset after the call
    with its trailing closures."""
    arguments = ""
    start = gap_end(code, index)
    if code.startswith("(", start):
        index = skip_balanced(code, start)
        arguments = code[start + 1 : index - 1]
    closures = 0
    while True:
        start = gap_end(code, index)
        if closures and (label := CLOSURE_LABEL.match(code, start)):
            start = label.end()
        if not code.startswith("{", start):
            return arguments, index
        index = skip_balanced(code, start)
        closures += 1


def modifiers(code: str, index: int) -> Iterator[tuple[str, str]]:
    """The name and arguments of each modifier chained to the expression ending at `index`."""
    while modifier := MODIFIER.match(code, gap_end(code, index)):
        arguments, index = call_end(code, modifier.end())
        yield modifier.group(1), arguments


def argument(arguments: str, *labels: str) -> str | None:
    """The expression passed under one of `labels`, without its blanks."""
    depth, start, parts = 0, 0, []
    for index, character in enumerate(arguments):
        if character in "([{":
            depth += 1
        elif character in ")]}":
            depth -= 1
        elif character == "," and depth == 0:
            parts.append(arguments[start:index])
            start = index + 1
    parts.append(arguments[start:])
    for part in parts:
        label, colon, value = part.partition(":")
        if colon and label.strip() in labels:
            return "".join(value.split())
    return None


def unguarded(source: str) -> list[tuple[int, str, str]]:
    """(line, field, binding) of each field whose chain does not guard its own binding."""
    code = code_only(source)
    found = []
    for field in FIELD.finditer(code):
        arguments, end = call_end(code, field.end())
        binding = argument(arguments, "text", "value") or ""
        if not any(
            name == GUARD and argument(passed, "of") == binding
            for name, passed in modifiers(code, end)
        ):
            kind = field.group(1) or field.group(2)
            found.append((code.count("\n", 0, field.start()) + 1, kind, binding))
    for field in APPKIT.finditer(code):
        if not APPKIT_LABEL.match(code, field.end()):
            kind = field.group(1) or field.group(2)
            found.append((code.count("\n", 0, field.start()) + 1, kind, kind))
    return sorted(found)


def violations(files: dict[str, str], allowlist: list[dict]) -> list[str]:
    allowed: dict[tuple[str, str], int] = {}
    problems = []
    for entry in allowlist:
        key = (entry["file"], entry["binding"])
        if key in allowed or not str(entry.get("reason", "")).strip():
            problems.append(f"{ALLOWLIST}: {key[0]} {key[1]}: listed twice or without a reason")
        allowed[key] = entry["fields"]
    found: dict[tuple[str, str], list[tuple[int, str]]] = {}
    for path, source in sorted(files.items()):
        for line, field, binding in unguarded(source):
            found.setdefault((path, binding), []).append((line, field))
    for (path, binding), fields in found.items():
        if len(fields) != allowed.get((path, binding), 0):
            problems.extend(
                f"{path}:{line}: {field} bound to `{binding}` takes a path of this computer into "
                f"another machine's text: add .{GUARD}(of: <its binding>, for: client) (an AppKit "
                f"field cannot take it: use a SwiftUI one), or say in {ALLOWLIST} why it never "
                f"belongs to a machine"
                for line, field in fields
            )
    problems.extend(
        f"{ALLOWLIST}: {path} {binding}: {count} fields listed, "
        f"{len(found.get((path, binding), []))} found"
        for (path, binding), count in sorted(allowed.items())
        if count != len(found.get((path, binding), []))
    )
    return problems


def main() -> int:
    root = Path(__file__).resolve().parent.parent
    files = {
        path.relative_to(root).as_posix(): path.read_text(encoding="utf-8")
        for relative in SOURCES
        for path in swift_files(root, relative)
    }
    allowlist = json.loads((root / ALLOWLIST).read_text(encoding="utf-8"))
    problems = violations(files, allowlist)
    for problem in problems:
        print(problem, file=sys.stderr)
    return 1 if problems else 0


if __name__ == "__main__":
    sys.exit(main())
