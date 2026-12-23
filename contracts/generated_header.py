"""The one header every generated output carries.

It names the source file and nothing else. A hash of the source would change with every edit to
the source, so two pull requests that edit different parts of the same contract would conflict in
every output. `generate.py --check` compares the whole regenerated content, so a stale output is
caught without it.
"""

import subprocess
from pathlib import Path

# The prefix that marks an output, on its first line. The generator's tests check every output against it.
PREFIX = "Generated from contracts/"
MARKS = tuple(comment + PREFIX for comment in ("// ", "# "))
# The outputs a gate can tell without their text; `schema.json` has no header at all.
NAMES = frozenset({"generated.rs", "Generated.swift", "generated.ts", "schema.json"})


def is_generated(path, source):
    """Whether the gates take the file for an output of the generator: by its name, or by its first line.
    `generate.py --check` holds this to what the generator writes (`impostors`)."""
    return Path(path).name in NAMES or source.startswith(MARKS)


def impostors(root, outputs):
    """The files of the checkout that pass for an output and that the generator does not write."""
    listed = subprocess.run(["git", "ls-files", "--cached", "--others", "--exclude-standard", "-z"],
                            cwd=root, capture_output=True, text=True, check=True).stdout
    found = []
    for path in sorted(set(listed.split("\0")) - {"", *outputs}):
        if (root / path).is_file():
            with (root / path).open(encoding="utf-8", errors="replace") as file:
                if is_generated(path, file.read(max(map(len, MARKS)))):
                    found.append(path)
    return found


def header_text(source):
    """The header text for an output produced from `source` (a path under contracts/)."""
    if not source.startswith("contracts/"):
        raise ValueError(f"{source} is not a contract file")
    return f"Generated from {source}. Do not edit."


def rustfmt(source):
    """`source` formatted the way the repository's Rust is."""
    return subprocess.run(
        ["rustfmt", "--edition", "2024"], input=source, text=True, capture_output=True, check=True
    ).stdout
