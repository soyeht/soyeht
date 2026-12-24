"""Every constant of `engine/soyeht-protocol/src/limits.rs` has a reader in Rust, or is listed here.

A limit the contract names and no code reads is a promise nobody keeps: changing it changes
nothing. A read is a path through the module (`limits::NAME`, or a `use` of `limits::{..}` that
names it) in production Rust that no generator wrote. A constant of the same name declared
elsewhere is not a read, and neither is a comment, a string or a test. A crate with a `limits`
module of its own reads the protocol's only through a path that starts at `soyeht_protocol`.

A limit without one is in one of the two lists below with the reason. An entry fails when a
reader appears, so the lists cannot go stale.
"""

import json
import re
import sys
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
# Appended, so that no script shadows a module of `contracts/`.
sys.path.append(str(ROOT / "scripts"))

from check_dead_pub import lower_camel
from check_swallowed_errors import (
    RUST_ROOTS,
    blank_literals_and_comments,
    production_files,
    without_test_items,
)
from generated_outputs import is_generated
from hardening_gate import test_module_files as files_of_test_modules

LIMITS = ROOT / "engine/soyeht-protocol/src/limits.rs"
SCHEMA = json.loads((ROOT / "contracts/protocol.json").read_text(encoding="utf-8"))
DECLARED = re.compile(r"^pub const (\w+):", re.M)
THROUGH_THE_MODULE = re.compile(r"\blimits::(\{[^}]*\}|\w+)")
# The same, written from the protocol crate's name, with or without a group around it.
THROUGH_THE_PROTOCOL = re.compile(
    r"\bsoyeht_protocol::(?:\{(?:[^;{}]|\{[^}]*\})*?)?" + THROUGH_THE_MODULE.pattern[2:]
)
OWN_MODULE = re.compile(r"\bmod\s+limits\b")
CONSTANT = re.compile(r"\b[A-Z][A-Z0-9_]*\b")

# Enforced by the `maxLength` of the request fields named, which repeats the number: the engine
# validates the parameters of every request against the schema.
ENFORCED_BY_THE_SCHEMA = {
    "AVATAR_PROVIDER_ID_CHARS": ("AvatarVoice.providerId", "AvatarHearing.providerId"),
    "AVATAR_VOICE_ID_CHARS": ("AvatarVoice.voiceId",),
    "AVATAR_LANGUAGE_CHARS": ("AvatarHearing.language",),
    "AVATAR_SETTING_CHARS": ("AvatarAssignParams.model", "AvatarAssignParams.effort"),
    "AVATAR_KIND_CHARS": ("AvatarCreateParams.kind",),
}
NO_READER_YET = {
    "DIAGNOSTIC_MESSAGE_CHARS": "no reader yet: engine/soyeht-lsp/src/model.rs types 4096, and "
    "counts bytes where the contract says characters",
    "MOVE_KEEP_DAYS": "no reader yet: no production code calls soyeht_vcs::carry::expire, so the "
    "references of a move are never removed",
}
LISTED = {**ENFORCED_BY_THE_SCHEMA, **NO_READER_YET}


def reads(code, through=THROUGH_THE_MODULE):
    """The constants `code` reaches through the `limits` module."""
    return {name for path in through.findall(code) for name in CONSTANT.findall(path)}


def crate_of(path):
    return path.split("/src/")[0]


def crates_with_their_own_limits(code_of):
    """The crates, the protocol's apart, that declare a module named `limits`."""
    protocol = crate_of(LIMITS.relative_to(ROOT).as_posix())
    declaring = {crate_of(path) for path, code in code_of.items() if OWN_MODULE.search(code)}
    return declaring - {protocol}


def reads_of(code_of):
    """The constants of the protocol's limits read by `code_of`, a source without tests by path."""
    shadowing = crates_with_their_own_limits(code_of)
    return {
        name
        for path, code in code_of.items()
        for name in reads(
            code, THROUGH_THE_PROTOCOL if crate_of(path) in shadowing else THROUGH_THE_MODULE
        )
    }


def production_reads():
    sources = {
        path.relative_to(ROOT).as_posix(): path.read_text(encoding="utf-8")
        for root in RUST_ROOTS
        for path in production_files(ROOT, root, ".rs")
    }
    masked = {path: blank_literals_and_comments(source) for path, source in sources.items()}
    test_files = files_of_test_modules(masked)
    return reads_of(
        {
            path: without_test_items(code)
            for path, code in masked.items()
            if path not in test_files and not is_generated(path, sources[path])
        }
    )


class LimitReaderTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.declared = set(DECLARED.findall(LIMITS.read_text(encoding="utf-8")))
        cls.read = production_reads()

    def test_every_limit_is_read_or_listed(self):
        unread = sorted(self.declared - self.read - set(LISTED))
        self.assertEqual(
            unread,
            [],
            "no Rust code reads these through `limits::`; read them, or list them in "
            "contracts/test_limit_readers.py with the reason",
        )

    def test_a_listed_limit_exists_and_has_no_reader(self):
        self.assertEqual(sorted(set(LISTED) - self.declared), [], "not in limits.rs")
        self.assertEqual(sorted(set(LISTED) & self.read), [], "read now: remove from the list")
        self.assertEqual(
            len(LISTED),
            len(ENFORCED_BY_THE_SCHEMA) + len(NO_READER_YET),
            "a limit is in two lists",
        )

    def test_the_request_schema_repeats_the_number(self):
        for name, fields in ENFORCED_BY_THE_SCHEMA.items():
            limit = SCHEMA["x-limits"][lower_camel(name.lower())]
            for field in fields:
                definition, property_name = field.split(".")
                rule = SCHEMA["$defs"][definition]["properties"][property_name]
                self.assertEqual(rule.get("maxLength"), limit, f"{field} and {name}")

    def test_only_a_path_through_the_module_is_a_read(self):
        code = blank_literals_and_comments(
            "use soyeht_protocol::{ErrorKind, limits::{A_BYTES, B_BYTES as LONGEST}};\n"
            "let x = soyeht_protocol::limits::C_BYTES;\n"
            "const D_BYTES: usize = 1; // limits::E_BYTES\n"
            'let y = D_BYTES + "limits::F_BYTES".len();\n'
            "#[cfg(test)]\nmod tests { use limits::G_BYTES; }\n"
        )
        self.assertEqual(
            reads(without_test_items(code)), {"A_BYTES", "B_BYTES", "LONGEST", "C_BYTES"}
        )

    def test_a_crates_own_limits_module_is_not_the_protocols(self):
        code_of = {
            "engine/own/src/lib.rs": "mod package;",
            "engine/own/src/package/mod.rs": "pub(crate) mod limits;\nlet a = limits::A_BYTES;",
            "engine/own/src/fetch.rs": "use super::limits::{B_BYTES};\n"
            "use soyeht_protocol::{Role, limits::{C_BYTES}};\n"
            "let d = soyeht_protocol::limits::D_BYTES;",
            "engine/other/src/lib.rs": "use soyeht_protocol::limits;\nlet e = limits::E_BYTES;",
            "engine/soyeht-protocol/src/lib.rs": "pub mod limits;\nlet f = limits::F_BYTES;",
        }
        self.assertEqual(reads_of(code_of), {"C_BYTES", "D_BYTES", "E_BYTES", "F_BYTES"})


if __name__ == "__main__":
    unittest.main()
