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
    f"{MAC}TaskDetailSheet.swift",
    f"{MAC}ProjectTrustSheet.swift",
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
# A file of a resting surface (or a picture of one) that draws something raised or inset, and why.
ALLOWED: dict[str, str] = {
    f"{VIEWS}/top_bar.rs": "the top bar rests on the window: the selected tab is a plate",
    f"{VIEWS}/rail.rs": "the active rail item rests on the window and is raised",
    f"{VIEWS}/ui.rs": "top_bar_button, the raised button of the top bar",
    f"{VIEWS}/theme_swatch.rs": "the Appearance swatch is a picture of a theme's own surfaces",
    f"{MAC}EditorHistoryViews.swift": "the history sheet still draws two `paneWell` regions, "
    "to move to the flat hairline field",
    f"{MAC}HarnessLoadStateRow.swift": "its `pane` style is drawn inside a pane, whose wells "
    "stay; the floating style is flat",
}

NEUMORPHIC = re.compile(
    r"\bneo::(?:raised|raised_shadows|well)\b|\braised_chip\b|\bfield_well\b"
    r"|\.neoRaised\s*\(|\.neoWell\s*\(|\.neoAccent\s*\(|\.paneWell\s*\(|\bNeoPillButtonStyle\b"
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
    files = [path.relative_to(root).as_posix() for path in sorted(views.rglob("*.rs"))]
    mac = MAC_FILES if (root / MAC).is_dir() else ()
    for relative in (*files, *mac):
        path = root / relative
        if not path.is_file():
            problems.append(f"{relative}: floating surface file not found")
        elif relative not in ALLOWED:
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
