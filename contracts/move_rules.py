"""The rules of a move that the engine enforces, and the checks that keep its words complete.

`x-moveSecretNames` is the list of names a move never carries (contract 26, section 5.4): the
engine enforces it on both ends, so it is a section of its own and not client policy, and it is
generated into the `move_rules` module of `soyeht_protocol`. A client sees only the names the
engine returns.

The same module checks what the clients draw from `x-clientPolicy`: a refusal, a warning and a
phase of a move each have their words, and a word fills only the values the contract names.
"""

import json
import re

from generated_header import rustfmt

RUST_OUTPUT = "engine/soyeht-protocol/src/move_rules.rs"
SECRET_NAMES = "x-moveSecretNames"
# A name is compared without regard to case, so it is written in lower case; `*` stands for any
# run of characters, and nothing else is a wildcard.
NAME = re.compile(r"[a-z0-9._*-]+")
# The values a word of a move fills, and what supplies each (contract 26, sections 7 and 10).
PLACEHOLDERS = {
    "machine", "harness", "size", "limit", "operation", "folder", "name", "origin", "done",
    "total", "time", "mode", "branch", "original",
}  # fmt: skip
# The enums whose every value has words: the prefix of the text, and the group it is under.
WORDED = {"MoveRefusal": "moveRefusal", "MoveWarningKind": "moveWarning", "MovePhase": "moveProgress"}
FALLBACK = "moveRefusalOther"


def pascal(value):
    return "".join(part[:1].upper() + part[1:] for part in value.split("_"))


def validate_names(names):
    if not isinstance(names, list) or not names:
        raise ValueError(f"{SECRET_NAMES} lists the names a move never carries")
    for name in names:
        if not isinstance(name, str) or not NAME.fullmatch(name):
            raise ValueError(f"{SECRET_NAMES}: {name!r} is not a lower-case name pattern")
    if len(set(names)) != len(names):
        raise ValueError(f"{SECRET_NAMES} lists a name twice")


def validate_texts(schema):
    """Every value of an enum of words has its text, and a text names only values the contract has."""
    texts = schema["x-clientPolicy"]["texts"]
    for enum, prefix in WORDED.items():
        for value in schema["$defs"][enum]["enum"]:
            if prefix + pascal(value) not in texts:
                raise ValueError(f"x-clientPolicy.texts needs {prefix + pascal(value)} for {enum} {value}")
    if FALLBACK not in texts:
        raise ValueError(f"x-clientPolicy.texts needs {FALLBACK}, for a reason this build does not know")
    for key, text in texts.items():
        if key.startswith("move") and not set(re.findall(r"\{([a-zA-Z]+)\}", text)) <= PLACEHOLDERS:
            raise ValueError(f"x-clientPolicy.texts.{key} fills a value no move supplies")


def validate_limits(limits):
    """The numbers a move's limits imply of one another."""
    if limits["moveParts"] * limits["movePartBytes"] < limits["moveBytes"]:
        raise ValueError("moveParts of movePartBytes cannot carry moveBytes")
    if limits["moveGitBytes"] > limits["moveBytes"]:
        raise ValueError("moveGitBytes is part of moveBytes")
    # The names a manifest lists travel in one JSON message.
    if limits["moveListedFiles"] * limits["moveListedNameBytes"] * 2 > limits["jsonBytes"]:
        raise ValueError("the names a manifest lists must fit jsonBytes")


def validate(schema):
    validate_names(schema[SECRET_NAMES])
    validate_texts(schema)
    validate_limits(schema["x-limits"])


def render_rust(names, header):
    items = ", ".join(json.dumps(name) for name in names)
    return (
        f"{header}"
        "/// The names of the files a move never carries, because they look like secrets (contract 26,\n"
        "/// section 5.4). A name is compared without regard to case, and `*` stands for any run of\n"
        "/// characters, so `.env.*` is `.env.local`.\n"
        f"pub const SECRET_NAMES: [&str; {len(names)}] = [{items}];\n"
    )


def render_move_rules(schema, header):
    """The generated file for protocol.json's `x-moveSecretNames`, under the shared `header`."""
    validate(schema)
    return {RUST_OUTPUT: rustfmt(render_rust(schema[SECRET_NAMES], header))}
