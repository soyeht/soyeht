"""Which files a generator wrote, for every gate that measures or scans what people write.

The rule is `is_generated` of `contracts/generated_header.py`, beside the header it looks for.
"""

from __future__ import annotations

import importlib.util
from pathlib import Path


def _rule():
    path = Path(__file__).resolve().parents[1] / "contracts/generated_header.py"
    spec = importlib.util.spec_from_file_location("generated_header", path)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


_RULE = _rule()
GENERATED_NAMES: frozenset[str] = _RULE.NAMES


def is_generated(path: str, source: str) -> bool:
    """A file a generator wrote: never measured, never edited by hand."""
    return _RULE.is_generated(path, source)
