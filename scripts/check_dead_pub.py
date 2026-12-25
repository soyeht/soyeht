#!/usr/bin/env python3
"""Fail on `pub fn` items of engine and desktop crates that no production code references.

A public function that only tests call is dead code the compiler cannot see, because
`pub` hides it from the unused-code lint. The check lists every `pub fn` in the
production code of `engine/` and `apps/desktop` whose name appears in no other production Rust file or
line of the repository (`engine/`, `apps/desktop`, and the Rust that
`contracts/generate.py` writes), or, for a function of `apps/android/core`, by name in the Kotlin app of `apps/android/app`, which calls
the core's exported methods in lower camel case (ADR 0134). The match is by name, so a name shared
with another item or a trait method counts as used: the check misses some dead code
and never reports live code, apart from the reviewed entries of
`scripts/dead_pub_allowlist.json`.

Test code neither defines nor references a name: `tests/` directories, test-support files, and what
`#[cfg(test)]` or a test-only cargo feature (`test-hooks`, `test-support`) compiles, be it an item
or a module in a file of its own with its submodules. No product build has these features:
`check_no_test_backdoors.py` fails when a manifest of the same three workspaces turns one on
anywhere but in a development dependency or in the other test feature (ADR 0091).

Delete the function (and the tests that only exercise it), or, when a table or generated
code reaches it in a way the name does not show, add `"path::name": "reason"` to the
allowlist. An allowlist entry that no longer matches a candidate fails the check, so the
list cannot go stale.
"""

from __future__ import annotations

import re
from collections import Counter
from pathlib import Path

from check_no_test_backdoors import TEST_FEATURES
from check_swallowed_errors import (
    RUST_ROOTS,
    blank_literals_and_comments,
    rust_files,
    test_item_end,
    test_item_spans,
)
from dead_declarations import problems_of, run
from hardening_gate import MODULE_FILE, child_module_paths, mask, test_module_files

ALLOWLIST = Path(__file__).resolve().with_name("dead_pub_allowlist.json")
UNLISTED = (
    "{path}:{line}: pub fn {name} is never called by production code; delete it "
    "(and the tests that only use it), or allowlist it with a reason"
)
# `#[cfg(feature = "test-hooks")]`, alone or as `any(test, feature = "test-hooks")`.
TEST_FEATURE = (
    r'#\[cfg\((?:any\(\s*test\s*,\s*)?feature\s*=\s*"(?:'
    + "|".join(TEST_FEATURES)
    + r')"\s*\)?\)\]'
)
TEST_FEATURE_ATTRIBUTE = re.compile(TEST_FEATURE)
TEST_FEATURE_MODULE = re.compile(TEST_FEATURE + r"(?:\s*#\s*\[[^\]]*\])*\s*" + MODULE_FILE)
PUB_FN = re.compile(r"^[ \t]*pub(?:[ \t]+(?:const|async|unsafe))*[ \t]+fn[ \t]+(\w+)", re.M)
IDENTIFIER = re.compile(r"[A-Za-z_]\w*")
# The Kotlin app calls the methods the core exports through UniFFI, which names them in lower camel case.
KOTLIN_ROOT = "apps/android/app/src/main/kotlin"
# Only what the core defines is reached from Kotlin: a name in another crate is not excused by one there.
CORE_ROOT = "apps/android/core/"
# `#[serde(with = "module")]` calls these two by name.
CALLED_BY_SERDE = {"serialize", "deserialize"}


def production_code(path: Path) -> str:
    """The file with its literals, comments and test-only items blanked."""
    source = path.read_text(encoding="utf-8")
    code = blank_literals_and_comments(source)
    # The feature's name is a literal, so the attribute is read from the text that keeps them. Every
    # item is measured before any is blanked: one inside another, or one with both attributes, has
    # no end of its own afterwards.
    spans = test_item_spans(code) + [
        (found.start(), test_item_end(code, found.end()))
        for found in TEST_FEATURE_ATTRIBUTE.finditer(mask(source, keep_strings=True)[0])
    ]
    for start, end in spans:
        code = code[:start] + re.sub(r"[^\n]", " ", code[start:end]) + code[end:]
    return code


def product_files(root: Path) -> list[Path]:
    """The Rust files a product build compiles: no test module and none behind a test feature."""
    files = {path.relative_to(root).as_posix(): path for path in rust_files(root)}
    sources = {name: path.read_text(encoding="utf-8") for name, path in files.items()}
    test_modules = test_module_files(
        {name: mask(source)[0] for name, source in sources.items()},
        [
            candidate
            for name, source in sources.items()
            for found in TEST_FEATURE_MODULE.finditer(mask(source, keep_strings=True)[0])
            for candidate in child_module_paths(name, found.group(1))
        ],
    )
    return [path for name, path in files.items() if name not in test_modules]


def referenced_names(root: Path, files: list[Path]) -> Counter[str]:
    """Count each identifier that is not the name right after `fn` (a definition)."""
    counts: Counter[str] = Counter()
    # `generated.rs` is not one of `files`, but generated code calls into the crates, so it
    # counts as a reference.
    files = files + sorted(path for relative in RUST_ROOTS for path in (root / relative).rglob("generated.rs"))
    for path in files:
        previous = ""
        for name in IDENTIFIER.findall(production_code(path)):
            if previous != "fn":
                counts[name] += 1
            previous = name
    return counts


def kotlin_names(root: Path) -> set[str]:
    """Every identifier the Kotlin app writes."""
    return {
        name
        for path in sorted((root / KOTLIN_ROOT).rglob("*.kt"))
        for name in IDENTIFIER.findall(path.read_text(encoding="utf-8"))
    }


def lower_camel(name: str) -> str:
    head, *rest = name.split("_")
    return head + "".join(part.capitalize() for part in rest)


def candidates(root: Path) -> list[tuple[str, int, str]]:
    """Return (path, line, name) for every unreferenced `pub fn`."""
    files = product_files(root)
    counts = referenced_names(root, files)
    kotlin = kotlin_names(root)
    found: list[tuple[str, int, str]] = []
    for path in files:
        code = production_code(path)
        relative = path.relative_to(root).as_posix()
        for match in PUB_FN.finditer(code):
            name = match.group(1)
            called_by_kotlin = relative.startswith(CORE_ROOT) and lower_camel(name) in kotlin
            if counts[name] == 0 and name not in CALLED_BY_SERDE and not called_by_kotlin:
                found.append((relative, code.count("\n", 0, match.start()) + 1, name))
    return found


problems = problems_of(candidates, UNLISTED, "dead pub fn")


if __name__ == "__main__":
    raise SystemExit(run(__doc__, ALLOWLIST, problems))
