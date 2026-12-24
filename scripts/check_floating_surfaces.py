"""Keep floating surfaces flat: menus, popovers, tooltips, sheets and Preferences.

A floating surface sits above the window, so it is never neumorphic: it is a flat `face` with a
hairline and the `floating` shadow (`neo::floating` on the desktop), and nothing inside it is raised
or inset. Only what rests on the window is neumorphic: the pane shell, the top bar and the active
rail item.

The gate reads every file of the desktop's `views/`, so a new popover file is covered the day it is
added, and rejects the raised and inset helpers in it. The Mac's files are not all floating, so
`MAC_FILES` lists the ones that are (ADR 0191). `ALLOWED` lists the few files of a resting
surface that use them, each with the reason; an entry whose file no longer needs it fails the gate,
so the list cannot outlive its need.
"""

from __future__ import annotations

import pathlib
import re
import sys

from check_mac_view_colors import code_only

VIEWS = "apps/desktop/crates/soyeht-desktop/src/views"
# Mac and shared files of floating surfaces. `WorkspaceWindow.swift` and `MacStyle.swift` are left
# out because they also draw what rests on the window (the tab bar and the rail), which stays raised.
MAC = "apps/mac/Sources/"
SHARED = "apps/shared/Sources/SoyehtClient/"
MAC_FILES: tuple[str, ...] = (
    f"{MAC}PreferencesPanel.swift",
    f"{MAC}GeneralPreferencesPanel.swift",
    f"{MAC}ThemePreferencesPanel.swift",
    f"{MAC}PreferencesHarnesses.swift",
    f"{MAC}PreferencesSwitchPanels.swift",
    f"{MAC}SkillsPreferencesPanel.swift",
    f"{MAC}ReadinessChecklistView.swift",
    f"{MAC}UsageViews.swift",
    f"{MAC}NewTaskSheet.swift",
    f"{MAC}NewTaskFields.swift",
    f"{MAC}TaskAttentionPopover.swift",
    f"{MAC}TaskDetailSheet.swift",
    f"{MAC}ProjectTrustSheet.swift",
    f"{MAC}QuestionSheet.swift",
    f"{MAC}NeedsYouPicker.swift",
    f"{MAC}EditorNavigationPalette.swift",
    f"{MAC}PairApprovalView.swift",
    f"{MAC}PaneAutomationControls.swift",
    f"{MAC}CrashNoticeView.swift",
    f"{MAC}MissingWorkspaceFolderBanner.swift",
    f"{MAC}AgentHarnessPicker.swift",
    f"{MAC}AgentHarnessSwitchPicker.swift",
    f"{MAC}MacAvatarSettingsSheet.swift",
    f"{MAC}PaneExperimentCapture.swift",
    f"{SHARED}FloatingSurface.swift",
    f"{SHARED}FloatingControls.swift",
    f"{SHARED}FloatingMenu.swift",
    f"{SHARED}FloatingMenuPopover.swift",
    f"{SHARED}AgentComposerControlViews.swift",
    f"{SHARED}AgentPermissionModeMenu.swift",
)
# A resting surface (or a picture of one) that draws something raised or inset, and why. The key is
# a file, or `file::function` when only that function of the file may.
ALLOWED: dict[str, str] = {
    f"{VIEWS}/rail.rs": "the active rail item rests on the window and is raised",
    f"{VIEWS}/theme_swatch.rs": "the Appearance swatch is a picture of a theme's own surfaces",
    f"{MAC}EditorHistoryViews.swift": "the history sheet still draws two `paneWell` regions, "
    "to move to the flat hairline field",
    f"{MAC}HarnessLoadStateRow.swift": "its `pane` style is drawn inside a pane, whose wells "
    "stay; the floating style is flat",
}

NEUMORPHIC = re.compile(
    r"\b(?:neo::)?(?:raised|raised_shadows|raised_chip)\s*\("
    r"|\bneo::(?:raised|raised_shadows|well)\b|\bneo::\{[^}]*\b(?:raised|raised_shadows|well)\b"
    r"|\braised_chip\b|\bfield_well\b"
    r"|\.neoRaised\s*\(|\.neoWell\s*\(|\.neoAccent\s*\(|\.paneWell\s*\(|\bNeoPillButtonStyle\b"
)


def violations(source: str) -> list[int]:
    """The lines of `source` that use a raised or inset helper, comments left out."""
    code = code_only(source)
    return sorted({code.count("\n", 0, match.start()) + 1 for match in NEUMORPHIC.finditer(code)})


def split_function(source: str, name: str) -> tuple[str, str]:
    """`source` with the function `name` blanked out (its lines kept, so line numbers hold), and the
    function itself. It finds only a function that starts at column 0 (not one in an `impl`). A
    function with no match leaves the source whole and the second part empty."""
    start = re.search(rf"^(?:pub(?:\([^)]*\))?\s+)?fn {re.escape(name)}\b", source, re.M)
    if not start:
        return source, ""
    end = re.search(r"^}", source[start.start() :], re.M)
    stop = start.start() + end.end() if end else len(source)
    body = source[start.start() : stop]
    blank = re.sub(r"[^\n]", " ", body)
    return source[: start.start()] + blank + source[stop:], body


def scan(root: pathlib.Path = pathlib.Path(".")) -> list[str]:
    problems: list[str] = []
    views = root / VIEWS
    if not views.is_dir():
        return [f"{VIEWS}: views directory not found"]
    allowed_files = {key.split("::")[0] for key in ALLOWED if "::" not in key}
    allowed_functions: dict[str, list[str]] = {}
    for key in ALLOWED:
        if "::" in key:
            file, function = key.split("::")
            allowed_functions.setdefault(file, []).append(function)
    files = [path.relative_to(root).as_posix() for path in sorted(views.rglob("*.rs"))]
    mac = MAC_FILES if (root / MAC).is_dir() else ()
    for relative in (*files, *mac):
        path = root / relative
        if not path.is_file():
            problems.append(f"{relative}: floating surface file not found")
            continue
        if relative in allowed_files:
            continue
        source = path.read_text(encoding="utf-8")
        for function in allowed_functions.get(relative, []):
            source, _ = split_function(source, function)
        for line in violations(source):
            problems.append(f"{relative}:{line}: raised or inset surface in a floating surface")
    for key, reason in ALLOWED.items():
        relative, _, function = key.partition("::")
        path = root / relative
        if not path.is_file():
            problems.append(f"{relative}: allowed file not found; remove {key} from ALLOWED")
            continue
        source = path.read_text(encoding="utf-8")
        if function:
            source = split_function(source, function)[1]
        if not violations(source):
            problems.append(f"{key}: is flat now; remove it from ALLOWED ({reason})")
    return problems


def main() -> int:
    problems = scan()
    for problem in problems:
        print(f"floating surface: {problem}; use neo::floating, hairlines and flat rows")
    return 1 if problems else 0


if __name__ == "__main__":
    sys.exit(main())
