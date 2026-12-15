#!/usr/bin/env python3
"""Keep floating surfaces flat: menus, popovers, tooltips, sheets and Preferences.

A floating surface sits above the window, so it is never neumorphic: it is a flat `face` with a
hairline and the `floating` shadow (`neo::floating` on the desktop), and nothing inside it is raised
or inset. Only what rests on the window is neumorphic: the pane shell and the active rail item.
This gate rejects the raised and inset helpers in the files that draw a floating surface.

`FILES` lists the files that are already flat. `ALLOWED` lists the files of a floating surface that
have not moved over yet, each with the reason; it shrinks to empty, and an entry whose file no
longer needs it fails the gate, so the list cannot outlive its need.
"""

from __future__ import annotations

import pathlib
import re
import sys

from check_mac_view_colors import code_only

DESKTOP = "apps/desktop/crates/soyeht-desktop/src/"
# Files that draw only floating surfaces (or the controls inside them), and are flat today.
FILES = (
    f"{DESKTOP}views/menus.rs",
    f"{DESKTOP}views/hint.rs",
    f"{DESKTOP}views/sheet.rs",
    f"{DESKTOP}views/form_fields.rs",
    f"{DESKTOP}views/option_row.rs",
    f"{DESKTOP}views/switch_popover.rs",
    f"{DESKTOP}views/harness_menu.rs",
    f"{DESKTOP}views/terminal_menu.rs",
    f"{DESKTOP}views/preferences.rs",
    f"{DESKTOP}views/prefs_voice.rs",
    f"{DESKTOP}views/prefs_voice_cloud.rs",
    f"{DESKTOP}views/prefs_voice_runtime.rs",
    f"{DESKTOP}views/prefs_skills.rs",
    f"{DESKTOP}views/prefs_usage.rs",
    f"{DESKTOP}views/prefs_harnesses.rs",
    f"{DESKTOP}views/avatar_settings.rs",
    f"{DESKTOP}views/avatar_voice_sections.rs",
    f"{DESKTOP}views/avatar_face.rs",
    f"{DESKTOP}views/trust_prompt.rs",
    f"{DESKTOP}views/pairing.rs",
    f"{DESKTOP}views/settings.rs",
    f"{DESKTOP}views/loop_panel.rs",
    f"{DESKTOP}views/tasks/mod.rs",
    f"{DESKTOP}views/tasks/detail.rs",
    f"{DESKTOP}views/tasks/new_task.rs",
)
# Mac and shared files of floating surfaces (ADR 0191). `WorkspaceWindow.swift` and
# `MacStyle.swift` are left out because they also draw what rests on the window (the tab bar and
# the rail), which stays raised.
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
    f"{SHARED}FloatingMenuPopover.swift",
    f"{SHARED}AgentComposerControlViews.swift",
    f"{SHARED}AgentPermissionModeMenu.swift",
)
# A floating surface that still draws something raised or inset, and why.
ALLOWED: dict[str, str] = {
    "apps/mac/Sources/EditorHistoryViews.swift": "the history sheet still draws two `paneWell` regions, "
    "to move to the flat hairline field",
    "apps/mac/Sources/HarnessLoadStateRow.swift": "its `pane` style is drawn inside a pane, whose "
    "wells stay; the floating style is flat",
}

NEUMORPHIC = re.compile(
    r"\bneo::(?:raised|well)\b|\braised_chip\b|\bfield_well\b"
    r"|\.neoRaised\s*\(|\.neoWell\s*\(|\.neoAccent\s*\(|\.paneWell\s*\(|\bNeoPillButtonStyle\b"
)


def violations(source: str) -> list[int]:
    """The lines of `source` that use a raised or inset helper, comments left out."""
    code = code_only(source)
    return sorted({code.count("\n", 0, match.start()) + 1 for match in NEUMORPHIC.finditer(code)})


def scan(root: pathlib.Path = pathlib.Path(".")) -> list[str]:
    problems: list[str] = []
    for relative in (*FILES, *MAC_FILES):
        path = root / relative
        if not path.is_file():
            problems.append(f"{relative}: floating surface file not found")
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
