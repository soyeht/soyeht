"""The tokens are the values the Mac client had before they were generated: each is proved against
the pre-generation Mac sources, and a token with no such source is listed in
`ADDED_AFTER_GENERATION` (or `ADDED_ROLES`, `ADDED_ELEVATIONS`)."""

import re
import subprocess
import unittest

from design_tokens import NUMERIC_SECTIONS
from test_design_tokens import ROOT, resolved, swift_palettes, tokens

# A commit of the public history whose Mac sources are byte-for-byte the ones of the last commit
# before the tokens were generated (0d33cdd4, which the public history does not hold): every file
# this test reads has the same blob there. The Mac values it holds are the contract.
BASE = "8351bb6f9fc94a3a44d1efc5b076b718dd91bba3"
SHARED = "apps/shared/Sources/SoyehtClient/"
MAC = "apps/mac/Sources/"
# Palette roles and elevations added after the tokens were generated (ADR 0189): the pre-generation
# Mac has no value to prove them against, so the contract is their only source.
ADDED_ROLES = {"window", "track", "cast"}
ADDED_ELEVATIONS = {"rail", "flat"}
# Tokens added after the tokens were generated: no pre-generation Mac literal exists to prove
# them against, so the contract is their only source. Add one only for a rule that is new.
ADDED_AFTER_GENERATION = {
    # The rim of `accent` round the pane that received a message from another agent (ADR 0188).
    ("paneShell", "flowRimWidth"),
    ("paneShell", "flowRimFadeSeconds"),
    ("paneLayout", "headerTickerMinimumWidth"),
    # The least width of the list of machines a window can show (contract 22), on the Mac, and the
    # widest the strip that names the machine on show grows.
    ("layout", "machineListMinWidth"),
    ("layout", "machineStripMaxWidth"),
    # The widest the permission mode chip of an agent pane header grows before its name truncates.
    ("paneLayout", "headerModeChipWidth"),
    # The height of the avatar's stage above the conversation, which the Mac and the phone draw.
    ("layout", "avatarStageHeight"),
    # The narrowest the sheet "Race this prompt" is drawn, on the Mac (contract 30).
    ("layout", "raceSheetMinWidth"),
    # The side of the avatar's square at the left of, or above, its conversation, on the Mac and in
    # the Windows and Linux app.
    ("layout", "avatarDockSide"),
    # The least the avatar's stage shrinks to when its pane is short, on the Mac and the phone.
    ("layout", "avatarStageCollapsedHeight"),
    # The avatar's face in a workspace's tab, on the Mac and in the Windows and Linux app.
    ("layout", "workspaceTabFace"),
    # The side of an avatar's picture in the picker of the avatar screen, on the Mac and the phone.
    ("layout", "avatarThumbnailSize"),
    # The needs-you picker (contract 24): its width, a row's height and how tall the list grows.
    ("layout", "needsYouPickerWidth"),
    ("layout", "needsYouRowHeight"),
    ("layout", "needsYouListMaximumHeight"),
    # The least the model and effort block of the popover that switches a pane's agent takes, so it
    # keeps its place while the models load, on the Mac and in the Windows and Linux app.
    ("layout", "switchConfigurationHeight"),
    ("paneLayout", "terminalFontSizeMinimum"),
    ("paneLayout", "terminalFontSizeMaximum"),
    ("paneLayout", "terminalFontSizeStep"),
    # The narrowest the composer's model and harness chips are cut to.
    ("composer", "chipMinimumWidth"),
    # The least the new-pane prompt's text keeps beside its shortcut hint, on the Mac.
    ("paneLayout", "newPaneHintTextWidth"),
    ("composer", "contextPercentageWidth"),
    ("glyph", "taskToolbarIcon"),
    ("glyph", "taskToolbarChevron"),
    # The smallest side of a control a finger presses (the phone's terminal keys).
    ("paneInterior", "touchTarget"),
    # The side of a small icon-only control on the Mac and iPad pointer (the code block's Copy).
    ("paneInterior", "iconButtonSize"),
    # What a short agent pane keeps for the newest message while the agent is silent (contract 04,
    # R17).
    ("paneInterior", "newestMessageRoom"),
    ("layout", "readinessWidth"),
    ("layout", "readinessRowHeight"),
    # The preview rule: the width of the line between the lines and the preview.
    ("paneLayout", "editorPreviewDividerWidth"),
    # The corner of a phone writing document's card, between the compact and the card radius.
    ("radius", "panel"),
    # Steps of the scale the preferences and task sheets drew inline (a 1, 9, 20 and 22 point
    # inset, a 14 point label), now named so no view types them.
    ("space", "x1"),
    ("space", "x9"),
    ("space", "x20"),
    ("space", "x22"),
    ("typeScale", "label"),
}
ADDED_AFTER_GENERATION |= {("space", "x24")}
# The Mac's window at its minimum size: the crash notice came after the generation, and the two
# least widths of the top bar's names are new.
ADDED_AFTER_GENERATION |= {
    ("layout", "crashNoticeWidth"),
    ("layout", "topBarMachineNameMinimumWidth"),
    ("layout", "workspaceTabTitleMinimumCharacters"),
}
# Floating surfaces (proposal C, ADR 0191): the menu, popover, tooltip, sheet and Preferences share one
# flat look. Their shadows, sizes and rows are new, so the contract is their only source.
ADDED_AFTER_GENERATION |= {
    # Its value changed on purpose (448 on the pre-generation Mac, 380 in proposal C: the width of a
    # popover with a form), so the old Mac literal no longer proves it.
    ("layout", "switchPopoverWidth"),
}
ADDED_AFTER_GENERATION |= {
    (section, key)
    for section, keys in {
        "floating": "ambientOffset ambientBlur ambientOpacity menuOffset menuBlur menuOpacity "
        "sheetOffset sheetBlur sheetOpacity scrimOpacity darkAmbientOpacity darkMenuOpacity "
        "darkSheetOpacity darkScrimOpacity hairlineWidth",
        "menu": "rowHeight rowHeightDetail rowHeightCommand padding rowRadius minWidth maxWidth "
        "iconSize checkSize chevronSize maxHeight iconGlyphSize checkGlyphSize",
        "control": "height radius focusWidth toggleWidth toggleHeight toggleKnobSize",
        "sheet": "width rowHeight closeSize",
        "preferences": "width height sidebarWidth",
    }.items()
    for key in keys.split()
}


def git(*arguments):
    return subprocess.run(["git", *arguments], cwd=ROOT, text=True, capture_output=True, check=False)


def ensure_base():
    """The pre-generation commit must be in the clone: fetch it when it is not, never skip."""
    if git("cat-file", "-e", f"{BASE}^{{commit}}").returncode == 0:
        return
    fetched = git("fetch", "--quiet", "--depth=1", "origin", BASE)
    if fetched.returncode != 0 or git("cat-file", "-e", f"{BASE}^{{commit}}").returncode != 0:
        raise AssertionError(
            f"commit {BASE} is not in this clone and could not be fetched: {fetched.stderr.strip()}"
        )


def base_file(path):
    ensure_base()
    result = git("show", f"{BASE}:{path}")
    if result.returncode != 0:
        raise AssertionError(f"{path} is not in commit {BASE}: {result.stderr.strip()}")
    return result.stdout


def squeezed(text):
    return re.sub(r"\s+", " ", text)


def enum_body(source, header):
    start = source.index(header)
    open_at = source.index("{", start)
    depth = 0
    for index in range(open_at, len(source)):
        depth += {"{": 1, "}": -1}.get(source[index], 0)
        if depth == 0:
            return source[open_at + 1 : index]
    raise ValueError(header)


def static_numbers(source, header):
    """`static let name[: Type] = number` lines of the enum that `header` opens."""
    body = enum_body(source, header)
    return {
        name: float(value)
        for name, value in re.findall(
            r"static let (\w+)(?:: \w+)? = ([0-9][0-9.]*)\s*(?:$|//)", body, re.M
        )
    }


class MacValuesAreUnchangedTests(unittest.TestCase):
    """The tokens are the values the Mac client had before they were generated."""

    def test_palettes_equal_the_pre_generation_swift_catalogue(self):
        old = swift_palettes(base_file(SHARED + "ThemePalette.swift"))
        self.assertEqual(tuple(old), tuple(tokens()["palettes"]))
        for name, palette in tokens()["palettes"].items():
            kept = {role: value for role, value in resolved(palette).items() if role not in ADDED_ROLES}
            self.assertEqual(kept, old[name], name)

    def test_theme_names_and_order_equal_the_pre_generation_catalogue(self):
        """The raw values are persisted: a rename would lose a person's chosen theme."""
        old = base_file(SHARED + "ThemePalette.swift")
        enum = enum_body(old, "enum TerminalColorTheme")
        cases = re.findall(r"^\s*case (neo\w+)$", enum, re.M)
        names = dict(re.findall(r'case \.(neo\w+): "([^"]+)"', enum))
        document = tokens()["palettes"]
        self.assertEqual(cases, ["neo" + n[:1].upper() + n[1:] for n in document])
        for palette_name, palette in document.items():
            theme = "neo" + palette_name[:1].upper() + palette_name[1:]
            self.assertEqual(names[theme], palette["displayName"], theme)

    def test_numeric_tokens_equal_the_pre_generation_swift_literals(self):
        document = tokens()
        for path, header, section, mapping in NUMERIC_SOURCES:
            numbers = static_numbers(base_file(path), header)
            names = mapping if mapping is not None else {name: name for name in numbers}
            for name, key in names.items():
                with self.subTest(path=path, name=name):
                    self.assertEqual(float(document[section][key]), numbers[name])
            if mapping is None:
                added = {key for name, key in ADDED_AFTER_GENERATION if name == section}
                self.assertEqual(set(document[section]) - set(numbers) - added, set(), section)

    def test_inline_metrics_equal_the_old_literals(self):
        document = tokens()
        for path, template, section, key in INLINE_LITERALS:
            literal = squeezed(template.format(document[section][key]))
            self.assertIn(literal, squeezed(base_file(path)), (section, key))

    def test_every_numeric_token_is_proved_against_an_old_mac_value(self):
        document = tokens()
        proved = {(s, k) for _, _, s, m in NUMERIC_SOURCES for k in (m or {}).values()}
        proved |= {(s, k) for _, _, s, m in NUMERIC_SOURCES if m is None for k in document[s]}
        proved |= {(s, k) for _, _, s, k in INLINE_LITERALS}
        every = {(s, k) for s in NUMERIC_SECTIONS for k in document[s]}
        self.assertEqual(every - proved - ADDED_AFTER_GENERATION, set())

    def test_elevations_and_fonts_equal_the_old_literals(self):
        document = tokens()
        style = base_file(MAC + "MacStyle.swift")
        for name, entry in document["elevation"].items():
            if name in ADDED_ELEVATIONS:
                continue
            if "offset" in entry:
                literal = f"static let {name} = Elevation(offset: {entry['offset']}, blur: {entry['blur']})"
            else:
                literal = (
                    f"static let {name} = Elevation(lightOffset: {entry['lightOffset']}, "
                    f"lightBlur: {entry['lightBlur']}, darkOffset: {entry['darkOffset']}, "
                    f"darkBlur: {entry['darkBlur']})"
                )
            self.assertIn(literal, style, name)
        self.assertIn(f'chromeFamily = "{document["fonts"]["chrome"]}"', style)
        self.assertIn(f'screenplayFamily = "{document["fonts"]["screenplay"]}"', style)
        terminal = base_file(SHARED + "MacTerminal.swift")
        self.assertIn(f'uiFamily = "{document["fonts"]["ui"]}"', terminal)
        self.assertIn(f'monoFamily = "{document["fonts"]["mono"]}"', terminal)


def identity(*names):
    return {name: name for name in names}


# (source file, enum header, token section, {Swift name: JSON key}); a mapping of None means
# every number of the enum is a token of that section with the same name.
NUMERIC_SOURCES = [
    (MAC + "MacStyle.swift", "enum Radius", "radius", None),
    (MAC + "MacStyle.swift", "enum Space", "space", None),
    (MAC + "MacStyle.swift", "enum TypeScale", "typeScale", None),
    (SHARED + "PaneShell.swift", "enum PaneShellMetrics", "paneShell", None),
    (SHARED + "PaneInteriorControls.swift", "enum PaneInteriorMetrics", "paneInterior", None),
    (SHARED + "AgentComposerControlViews.swift", "enum AgentComposerMetrics", "composer", None),
    (
        SHARED + "PaneLayoutSpacing.swift",
        "enum PaneLayoutSpacing",
        "paneLayout",
        identity("paneGap", "screenPadding", "gridPadding"),
    ),
    (
        SHARED + "PaneLayoutFloors.swift",
        "enum PaneLayoutContentMetrics",
        "paneLayout",
        identity(
            "paneCardInset",
            "paneStackSpacing",
            "terminalStateVerticalInset",
            "editorReviewHeight",
            "agentTaskHeight",
            "agentBodyTopInset",
            "agentControlsFixtureHeight",
            "agentDividerHeight",
            "agentTranscriptFixtureHeight",
            "agentComposerFixtureHeight",
            "webNavigationHeight",
            "webStatusHeight",
            "writingHeaderHeight",
            "textLineHeight",
            "textPageInset",
            "textCompactLines",
            "screenplayPageHorizontalInset",
            "presentationNumericRailHeight",
            "presentationFooterHeight",
            "newPaneBodyVerticalInset",
            "newPaneSectionSpacing",
            "newPaneHeadingHeight",
            "newPaneFormHeight",
            "newPaneMetadataHeight",
            "newPaneCompactFooterHeight",
        )
        | {
            "genericPaneHeaderHeight": "headerHeight",
            "genericPaneHeaderStateDotWidth": "headerStateDot",
            "genericPaneHeaderActionWidth": "headerActionWidth",
            "terminalFontPointSize": "terminalFontSize",
        },
    ),
    (
        SHARED + "PaneLayoutFloors.swift",
        "enum PaneLayoutFloorFormula",
        "paneLayout",
        {
            "agentComposerCharacters": "composerCharacters",
            "newPaneComposerCharacters": "composerCharacters",
            "newPaneControlChromeWidth": "composerControlChromeWidth",
        }
        | identity(
            "terminalColumns",
            "terminalRows",
            "editorColumns",
            "compactTextCharacters",
            "screenplayColumns",
            "minimumScreenplayPointSize",
        ),
    ),
    (
        SHARED + "PaneLayoutFloors.swift",
        "enum PaneLayoutContentMetrics",
        "editor",
        {
            "editorFontPointSize": "fontPointSize",
            "editorLineHeight": "lineHeight",
            "editorGutterWidth": "gutterWidth",
            "editorTextInset": "textInset",
            "editorHeaderHeight": "headerHeight",
            "editorTabHeight": "tabHeight",
            "editorViewportVerticalInset": "viewportVerticalInset",
            "editorStatusHeight": "statusHeight",
            "editorFindFieldHeight": "findFieldHeight",
            "editorProjectPanelWidth": "projectPanelWidth",
        },
    ),
    (
        MAC + "MacPaneLayoutMetrics.swift",
        "enum MacPaneLayoutMetrics",
        "layout",
        identity(
            "topBarHeight",
            "workspaceTabHeight",
            "topBarControlHeight",
            "workspaceTabMaximumWidth",
            "workspaceOverflowButtonWidth",
            "workspaceOverflowPopoverWidth",
            "workspaceOverflowPopoverMaximumHeight",
            "railWidth",
            "railButtonSize",
        ),
    ),
    (
        MAC + "WorkspaceTabBar.swift",
        "enum WorkspaceTabBarGlyph",
        "glyph",
        identity("tabClose", "chevron") | {"toggle": "topBarToggle", "newPane": "topBarNewPane"},
    ),
]

# Metrics the views spelled inline: the old text with the token's number in place.
INLINE_LITERALS = [
    (SHARED + "MacPresentationPolicy.swift", "windowInset: {},", "layout", "coverWindowInset"),
    (MAC + "EditorNavigationPalette.swift", ".frame(width: {})", "layout", "editorPaletteWidth"),
    (MAC + "WorkspaceWindow.swift", ".frame(width: {}).neoRaised", "layout", "pairRequestWidth"),
    (MAC + "WorkspaceTabBar.swift", "Color.clear.frame(width: {}, height:", "layout", "topBarLeadingInset"),
    (MAC + "AppRail.swift", ".frame(width: {}, height: 1)", "layout", "railDividerWidth"),
    (MAC + "AppRail.swift", ".font(.system(size: {}, weight: .medium))", "glyph", "rail"),
    (MAC + "UsageViews.swift", "Circle().stroke(MacTheme.well, lineWidth: {})", "usageRing", "trackWidth"),
    (
        MAC + "UsageViews.swift",
        "Circle().stroke(MacTheme.well, lineWidth: 5) }} .frame(width: {0}, height: {0})",
        "usageRing",
        "faceDiameter",
    ),
    (MAC + "UsageViews.swift", "UsageRingArc(presentation, lineWidth: {})", "usageRing", "arcWidth"),
    (
        MAC + "UsageViews.swift",
        "UsageRingArc(presentation, lineWidth: 3) .frame(width: {0}, height: {0})",
        "usageRing",
        "diameter",
    ),
    (
        MAC + "UsageViews.swift",
        "ProviderGlyph(reading.provider) .foregroundStyle(MacTheme.ink) .frame(width: {0}, height: {0})",
        "usageRing",
        "glyphSize",
    ),
    (
        MAC + "UsageViews.swift",
        "}} .frame(width: {0}, height: {0}) Text(presentation.percentage)",
        "usageRing",
        "diameter",
    ),
    (
        MAC + "UsageViews.swift",
        ".opacity(presentation.emphasis.ringOpacity) .frame(width: 40, height: {})",
        "usageRing",
        "height",
    ),
    (MAC + "UsageViews.swift", "MacTheme.chrome({}, weight: .bold)", "usageRing", "percentageSize"),
    (MAC + "UsageViews.swift", ".frame(height: {})", "usageRing", "percentageHeight"),
    (
        MAC + "EditorMarkdownPreview.swift",
        ".padding(.horizontal, MacTheme.Space.x10).frame(height: {})",
        "editor",
        "previewHeaderHeight",
    ),
    (
        MAC + "EditorMarkdownPreview.swift",
        ".frame(minWidth: {}, idealWidth: 360, maxWidth: 460, maxHeight: .infinity)",
        "editor",
        "previewMinWidth",
    ),
    (
        MAC + "EditorMarkdownPreview.swift",
        ".frame(minWidth: 260, idealWidth: {}, maxWidth: 460, maxHeight: .infinity)",
        "editor",
        "previewWidth",
    ),
    (
        MAC + "EditorMarkdownPreview.swift",
        ".frame(minWidth: 260, idealWidth: 360, maxWidth: {}, maxHeight: .infinity)",
        "editor",
        "previewMaxWidth",
    ),
    (
        MAC + "PaneAutomationControls.swift",
        ".frame(width: {}).foregroundStyle(MacTheme.ink) .neoRaised(radius: MacTheme.Radius.card",
        "layout",
        "loopPanelWidth",
    ),
    (
        MAC + "AgentHarnessPicker.swift",
        ".frame(width: {}, height: 510, alignment: .top)",
        "layout",
        "harnessPickerWidth",
    ),
    (MAC + "AgentHarnessPicker.swift", "}} .frame(height: {}) }} Divider()", "layout", "harnessListHeight"),
    (
        MAC + "AgentHarnessPicker.swift",
        'TextField("Search agents", text: $query) .textFieldStyle(.plain) '
        ".font(MacTheme.ui(MacTheme.TypeScale.caption, weight: .semibold)) "
        ".padding(.horizontal, MacTheme.Space.x10).frame(height: {})",
        "layout",
        "searchFieldHeight",
    ),
    (
        MAC + "AgentHarnessPicker.swift",
        'Text("Loading models…") }} .font(MacTheme.ui(MacTheme.TypeScale.caption, weight: .semibold)) '
        ".foregroundStyle(MacTheme.muted) .padding(.horizontal, MacTheme.Space.x10).frame(height: {})",
        "layout",
        "modelFieldHeight",
    ),
    (
        MAC + "TaskWorkspaceViews.swift",
        ".frame(minWidth: {}, maxWidth: .infinity, minHeight: 500, alignment: .top)",
        "layout",
        "taskColumnWidth",
    ),
    (
        MAC + "TaskWorkspaceViews.swift",
        ".frame(minWidth: 250, maxWidth: .infinity, minHeight: {}, alignment: .top)",
        "layout",
        "taskColumnMinHeight",
    ),
    (
        MAC + "TaskWorkspaceViews.swift",
        ".padding(20).frame(width: {}).background(MacTheme.face).foregroundStyle(MacTheme.ink)",
        "layout",
        "attentionPopoverWidth",
    ),
    (
        MAC + "TaskWorkspaceViews.swift",
        ".frame(width: {}, height: 826, alignment: .topLeading)",
        "layout",
        "taskSheetWidth",
    ),
    (
        MAC + "TaskWorkspaceViews.swift",
        ".frame(width: 460, height: {}, alignment: .topLeading)",
        "layout",
        "taskSheetHeight",
    ),
    (
        MAC + "TaskWorkspaceViews.swift",
        "Circle().fill(indicatorColor).frame(width: {0}, height: {0})",
        "layout",
        "taskDot",
    ),
    (
        MAC + "TaskWorkspaceViews.swift",
        ".frame(width: {}).foregroundStyle(MacTheme.ink)",
        "layout",
        "newTaskSheetWidth",
    ),
    (
        MAC + "TaskWorkspaceViews.swift",
        "minWidth: max({}, geometry.size.width)",
        "layout",
        "taskListMinimumWidth",
    ),
    (MAC + "TaskWorkspaceViews.swift", 'heading("KEY", width: {})', "layout", "taskListKeyWidth"),
    (
        MAC + "TaskWorkspaceViews.swift",
        'heading("STATE", width: {})',
        "layout",
        "taskListStateWidth",
    ),
    (
        MAC + "TaskWorkspaceViews.swift",
        'heading("PRIORITY", width: {})',
        "layout",
        "taskListPriorityWidth",
    ),
    (
        MAC + "TaskWorkspaceViews.swift",
        'heading("OWNER", width: {})',
        "layout",
        "taskListOwnerWidth",
    ),
    (
        MAC + "TaskWorkspaceViews.swift",
        'heading("WORKTREE", width: {})',
        "layout",
        "taskListWorktreeWidth",
    ),
    (MAC + "TaskWorkspaceViews.swift", 'heading("", width: {})', "layout", "taskListCommentsWidth"),
    (
        MAC + "TaskWorkspaceViews.swift",
        'heading("UPDATED", width: {})',
        "layout",
        "taskListUpdatedWidth",
    ),
    (
        MAC + "TaskWorkspaceViews.swift",
        ".frame(minWidth: {}, maxWidth: .infinity, alignment: .leading)",
        "layout",
        "taskListTitleMinimumWidth",
    ),
    (
        MAC + "TaskWorkspaceViews.swift",
        ".frame(height: {}).neoWell(radius: MacTheme.Radius.control)",
        "layout",
        "taskEditorHeight",
    ),
    (
        MAC + "TaskWorkspaceViews.swift",
        ".padding(.horizontal, 14).frame(height: {})",
        "layout",
        "taskFieldHeight",
    ),
    (
        MAC + "TaskWorkspaceViews.swift",
        ".frame(maxWidth: .infinity, minHeight: {})",
        "layout",
        "taskToolbarHeight",
    ),
    (
        MAC + "TaskWorkspaceViews.swift",
        'Image(systemName: "ellipsis").font(.system(size: {}, weight: .medium))',
        "glyph",
        "taskSheetMore",
    ),
    (
        MAC + "PreferencesPanel.swift",
        '.font(.system(size: {}, weight: .bold))',
        "glyph",
        "chipChevron",
    ),
    (
        SHARED + "PaneLayoutFloors.swift",
        "agentComposerCharacters * fonts.agent.characterWidth + {}),",
        "paneLayout",
        "composerControlChromeWidth",
    ),
    (
        SHARED + "PaneLayoutFloors.swift",
        "agentTaskHeight + {}",
        "paneLayout",
        "agentBodyBottomInset",
    ),
    (
        SHARED + "PaneLayoutFloors.swift",
        "+ ({} * PaneLayoutContentMetrics.editorLineHeight",
        "paneLayout",
        "editorMinimumRows",
    ),
    (
        SHARED + "PaneLayoutFloors.swift",
        "screenplayPageRatio = {}.0 / 8.5",
        "paneLayout",
        "screenplayPageHeightInches",
    ),
    (
        SHARED + "PaneLayoutFloors.swift",
        "screenplayPageRatio = 11.0 / {}",
        "paneLayout",
        "screenplayPageWidthInches",
    ),
    (
        SHARED + "PaneLayoutFloors.swift",
        "webViewportFixture = PaneLayoutSize(width: {}, height: 240)",
        "paneLayout",
        "webViewportWidth",
    ),
    (
        SHARED + "PaneLayoutFloors.swift",
        "webViewportFixture = PaneLayoutSize(width: 320, height: {})",
        "paneLayout",
        "webViewportHeight",
    ),
    (
        SHARED + "PaneLayoutFloors.swift",
        "presentationStage = PaneLayoutSize(width: {}, height: 180)",
        "paneLayout",
        "presentationStageWidth",
    ),
    (
        SHARED + "PaneLayoutFloors.swift",
        "presentationStage = PaneLayoutSize(width: 320, height: {})",
        "paneLayout",
        "presentationStageHeight",
    ),
]


if __name__ == "__main__":
    unittest.main()
