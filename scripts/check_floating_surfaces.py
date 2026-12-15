"""Keep floating surfaces flat: menus, popovers, tooltips, sheets and Preferences.

A floating surface sits above the window, so it is never neumorphic: it is a flat `face` with a
hairline and the `floating` shadow (`neo::floating` on the desktop), and nothing inside it is raised
or inset. Only what rests on the window is neumorphic: the pane shell, the top bar and the active
rail item.

The gate reads every file of the desktop's `views/`, so a new popover file is covered the day it is
added, and rejects the raised and inset helpers in it. `ALLOWED` lists the few files of a resting
surface that use them, each with the reason; an entry whose file no longer needs it fails the gate,
so the list cannot outlive its need.
"""

from __future__ import annotations

import pathlib
import re
import sys

from check_mac_view_colors import code_only

VIEWS = "apps/desktop/crates/soyeht-desktop/src/views"
# A file of a resting surface (or a picture of one) that draws something raised or inset, and why.
ALLOWED: dict[str, str] = {
    f"{VIEWS}/top_bar.rs": "the top bar rests on the window: the selected tab is a plate",
    f"{VIEWS}/rail.rs": "the active rail item rests on the window and is raised",
    f"{VIEWS}/ui.rs": "top_bar_button, the raised button of the top bar",
    f"{VIEWS}/theme_swatch.rs": "the Appearance swatch is a picture of a theme's own surfaces",
}

NEUMORPHIC = re.compile(
    r"\bneo::(?:raised|raised_shadows|well)\b|\braised_chip\b|\bfield_well\b"
    r"|\.neoRaised\s*\(|\.neoWell\s*\(|\.neoAccent\s*\(|\bNeoPillButtonStyle\b"
)


def violations(source: str) -> list[int]:
    """The lines of `source` that use a raised or inset helper, comments left out."""
    code = code_only(source)
    return sorted({code.count("\n", 0, match.start()) + 1 for match in NEUMORPHIC.finditer(code)})


def scan(root: pathlib.Path = pathlib.Path(".")) -> list[str]:
    problems: list[str] = []
    views = root / VIEWS
    if not views.is_dir():
        return [f"{VIEWS}: views directory not found"]
    for path in sorted(views.rglob("*.rs")):
        relative = path.relative_to(root).as_posix()
        if relative in ALLOWED:
            continue
        for line in violations(path.read_text(encoding="utf-8")):
            problems.append(f"{relative}:{line}: raised or inset surface in a floating surface")
    for relative, reason in ALLOWED.items():
        path = root / relative
        if not path.is_file():
            problems.append(f"{relative}: allowed file not found; remove it from ALLOWED")
        elif not violations(path.read_text(encoding="utf-8")):
            problems.append(f"{relative}: is flat now; remove it from ALLOWED ({reason})")
    return problems


def main() -> int:
    problems = scan()
    for problem in problems:
        print(f"floating surface: {problem}; use neo::floating, hairlines and flat rows")
    return 1 if problems else 0


if __name__ == "__main__":
    sys.exit(main())
