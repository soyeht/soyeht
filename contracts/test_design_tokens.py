import copy
import json
import re
import subprocess
import unittest
from pathlib import Path

from design_tokens import (
    ANDROID_SECTIONS,
    DEFAULT_PALETTE,
    DESKTOP_SECTION,
    FALLBACKS,
    KOTLIN_OUTPUT,
    NUMERIC_SECTIONS,
    RUST_OUTPUT,
    SWIFT_OUTPUT,
    expand_roles,
    render_tokens,
    validate_tokens,
)

ROOT = Path(__file__).resolve().parent.parent
# A commit of the public history whose Mac sources are byte-for-byte the ones of the last commit
# before the tokens were generated (0d33cdd4, which the public history does not hold): every file
# this test reads has the same blob there. The Mac values it holds are the contract.
BASE = "8351bb6f9fc94a3a44d1efc5b076b718dd91bba3"
SHARED = "apps/shared/Sources/SoyehtClient/"
MAC = "apps/mac/Sources/"
# Palette roles and elevations added after the tokens were generated (ADR 0189): the pre-generation
# Mac has no value to prove them against, so the contract is their only source.
ADDED_ROLES = {"window", "track"}
ADDED_ELEVATIONS = {"rail", "flat"}
# Tokens added after the tokens were generated: no pre-generation Mac literal exists to prove
# them against, so the contract is their only source. Add one only for a rule that is new.
ADDED_AFTER_GENERATION = {
    ("paneLayout", "headerTickerMinimumWidth"),
    # The widest the permission mode chip of an agent pane header grows before its name truncates.
    ("paneLayout", "headerModeChipWidth"),
    # The height of the avatar's stage above the conversation, which the Mac and the phone draw.
    ("layout", "avatarStageHeight"),
    # The least the avatar's stage shrinks to when its pane is short, on the Mac and the phone.
    ("layout", "avatarStageCollapsedHeight"),
    # The side of an avatar's picture in the picker of the avatar screen, on the Mac and the phone.
    ("layout", "avatarThumbnailSize"),
    # The needs-you picker (contract 24): its width, a row's height and how tall the list grows.
    ("layout", "needsYouPickerWidth"),
    ("layout", "needsYouRowHeight"),
    ("layout", "needsYouListMaximumHeight"),
    ("paneLayout", "terminalFontSizeMinimum"),
    ("paneLayout", "terminalFontSizeMaximum"),
    ("paneLayout", "terminalFontSizeStep"),
    ("composer", "chipsMinimumWidth"),
    ("composer", "contextPercentageWidth"),
    ("glyph", "taskToolbarIcon"),
    ("glyph", "taskToolbarChevron"),
    # The smallest side of a control a finger presses (the phone's terminal keys).
    ("paneInterior", "touchTarget"),
    # The side of a small icon-only control on the Mac and iPad pointer (the code block's Copy).
    ("paneInterior", "iconButtonSize"),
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


def tokens():
    """The token file with its derived roles (`window`, `track`) filled in, as the generator reads it."""
    return expand_roles(json.loads((ROOT / "contracts/design-tokens.json").read_bytes()))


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


def call_arguments(source, start):
    """The text between the parentheses of the call that opens at `start`."""
    depth = 0
    for index in range(start, len(source)):
        if source[index] == "(":
            depth += 1
        elif source[index] == ")":
            depth -= 1
            if depth == 0:
                return source[start + 1 : index]
    raise ValueError("unbalanced call")


def swift_palettes(source):
    """Every `static let name = make(...)` palette of a Swift source, with `make`'s fallbacks."""
    found = {}
    for match in re.finditer(r"static let (\w+) = make\(", source):
        body = call_arguments(source, match.end() - 1)
        palette = {}
        for label in (*PALETTE_ROLES, "wellLip", "syntaxType", "diffAdded"):
            value = re.search(rf'\b{label}: (?:"(#[0-9A-F]{{6}})"|(nil))', body)
            if value:
                palette[label] = value.group(1)
        for label in ("agents", "ansi"):
            colors = re.search(rf"\b{label}: \[(.*?)\]", body, re.S).group(1)
            palette[label] = re.findall(r'"(#[0-9A-F]{6})"', colors)
        palette.setdefault("wellLip", None)
        for role, slot in FALLBACKS.items():
            palette.setdefault(role, palette["ansi"][slot])
        found[match.group(1)] = palette
    return found


PALETTE_ROLES = (
    "screen canvas face hover well window ink secondary muted accent onAccent shadowDark shadowLight "
    "wellShadow wellRim track selection presentationLetterbox"
).split()


def resolved(palette):
    ansi = palette["ansi"]
    colors = {key: value for key, value in palette.items() if key != "displayName"}
    return colors | {role: palette.get(role, ansi[slot]) for role, slot in FALLBACKS.items()}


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


class TokenGenerationTests(unittest.TestCase):
    def test_every_output_renders_from_one_source(self):
        outputs = render_tokens(tokens())
        self.assertEqual(set(outputs), {SWIFT_OUTPUT, RUST_OUTPUT, KOTLIN_OUTPUT})
        for text in outputs.values():
            self.assertTrue(text.startswith("// Generated from contracts/design-tokens.json"))

    def test_generated_kotlin_carries_every_palette_and_number(self):
        document = tokens()
        kotlin = render_tokens(document)[KOTLIN_OUTPUT]
        for name, palette in document["palettes"].items():
            self.assertIn(f"    val {name} = Palette(", kotlin)
            for role in ("ink", "accent", "well"):
                self.assertIn(f"{role} = 0xFF{palette[role][1:]},", kotlin)
        for key, title in {**NUMERIC_SECTIONS, **ANDROID_SECTIONS}.items():
            self.assertIn(f"object {title} {{", kotlin)
            for name, value in document[key].items():
                self.assertIn(f"const val {name}: Float = {float(value)!r}f", kotlin)
        self.assertNotIn("windowWidth", kotlin)  # the desktop section is Rust-only

    def test_the_eink_palette_has_no_color_the_other_palettes_lack(self):
        """"No new colours": every value of the e-ink palette is one an existing palette already uses."""
        document = tokens()

        def colors(palette):
            found = {v for v in palette.values() if isinstance(v, str) and v.startswith("#")}
            return found | set(palette["agents"]) | set(palette["ansi"])

        existing = set().union(*(colors(p) for p in document["palettes"].values()))
        self.assertEqual(colors(document["einkPalette"]) - existing, set())

    def test_the_eink_palette_is_not_a_theme_and_needs_its_own_roles(self):
        document = tokens()
        outputs = render_tokens(document)
        self.assertNotIn("E-ink", outputs[SWIFT_OUTPUT])
        self.assertNotIn("E-ink", outputs[RUST_OUTPUT])
        self.assertIn('displayName = "E-ink"', outputs[KOTLIN_OUTPUT])
        # The e-ink sizes are the Android app's alone: no other client carries an unused name.
        self.assertIn("object Eink {", outputs[KOTLIN_OUTPUT])
        self.assertNotIn("Eink", outputs[SWIFT_OUTPUT])
        self.assertNotIn("pub mod eink", outputs[RUST_OUTPUT])
        for role in ("border", "dim"):
            missing = copy.deepcopy(document)
            del missing["einkPalette"][role]
            with self.assertRaises(ValueError):
                validate_tokens(missing)

    def test_generated_swift_palettes_read_back_as_the_json(self):
        swift = render_tokens(tokens())[SWIFT_OUTPUT]
        parsed = swift_palettes(swift)
        self.assertEqual(tuple(parsed), tuple(tokens()["palettes"]))
        for name, palette in tokens()["palettes"].items():
            self.assertEqual(parsed[name], resolved(palette), name)

    def test_generated_rust_carries_every_palette_color(self):
        rust = render_tokens(tokens())[RUST_OUTPUT]
        for name, palette in tokens()["palettes"].items():
            block = rust.split(f"static {re.sub(r'(?<=[a-z])(?=[A-Z])', '_', name).upper()}:")[1]
            block = block.split("};")[0]
            colors = re.findall(r"0x[0-9A-F]{6}", block)
            expected = [
                "0x" + value.removeprefix("#")
                for value in (
                    *(palette[r] for r in PALETTE_ROLES),
                    *([palette["wellLip"]] if palette["wellLip"] else []),
                    *palette["agents"],
                    *palette["ansi"],
                    resolved(palette)["syntaxType"],
                    resolved(palette)["diffAdded"],
                )
            ]
            self.assertCountEqual(colors, expected, name)

    def test_desktop_values_are_rust_only_and_never_change_the_mac_output(self):
        document = tokens()
        outputs = render_tokens(document)
        self.assertIn("pub mod desktop", outputs[RUST_OUTPUT])
        self.assertNotIn("windowWidth", outputs[SWIFT_OUTPUT])
        changed = copy.deepcopy(document)
        changed[DESKTOP_SECTION]["windowWidth"] += 1
        again = render_tokens(changed)
        self.assertEqual(again[SWIFT_OUTPUT], outputs[SWIFT_OUTPUT])
        self.assertNotEqual(again[RUST_OUTPUT], outputs[RUST_OUTPUT])

    def test_generated_swift_fits_the_formatter_line_length(self):
        """swift-format lints the generated file: no line past 100 columns but the header."""
        swift = render_tokens(tokens())[SWIFT_OUTPUT]
        for number, line in enumerate(swift.splitlines()[1:], start=2):
            self.assertLessEqual(len(line), 100, f"line {number}")

    def test_every_client_seeds_the_palette_the_file_names(self):
        """The default is named once, not first: the order and the names of the themes stay as they are."""
        document = tokens()
        outputs = render_tokens(document)
        self.assertEqual(document[DEFAULT_PALETTE], "sunriseGold")
        self.assertNotEqual(next(iter(document["palettes"])), document[DEFAULT_PALETTE])
        self.assertIn("seededDefault = TerminalColorTheme.neoSunriseGold\n", outputs[SWIFT_OUTPUT])
        self.assertIn("pub const DEFAULT: Self = Self::NeoSunriseGold;", outputs[RUST_OUTPUT])
        self.assertIn("val seededDefault: Palette = sunriseGold\n", outputs[KOTLIN_OUTPUT])
        other = copy.deepcopy(document)
        other[DEFAULT_PALETTE] = "deepHarbor"
        again = render_tokens(other)
        self.assertIn("TerminalColorTheme.neoDeepHarbor\n", again[SWIFT_OUTPUT])
        self.assertIn("Self::NeoDeepHarbor;", again[RUST_OUTPUT])
        self.assertIn("val seededDefault: Palette = deepHarbor\n", again[KOTLIN_OUTPUT])

    def test_the_default_must_name_a_palette(self):
        for value in ("nowhere", "", None):
            missing = copy.deepcopy(tokens())
            missing[DEFAULT_PALETTE] = value
            with self.assertRaises(ValueError):
                validate_tokens(missing)

    def test_the_desktop_section_must_come_last(self):
        document = tokens()
        reordered = {key: document[key] for key in document if key != DESKTOP_SECTION}
        reordered[DESKTOP_SECTION] = document[DESKTOP_SECTION]
        validate_tokens(reordered)
        first = {DESKTOP_SECTION: document[DESKTOP_SECTION]} | {
            key: value for key, value in document.items() if key != DESKTOP_SECTION
        }
        with self.assertRaises(ValueError):
            validate_tokens(first)

    def test_invalid_tokens_fail_closed(self):
        validate_tokens(tokens())
        cases = []
        bad_hex = copy.deepcopy(tokens())
        bad_hex["palettes"]["milk"]["ink"] = "#3e4a66"
        cases.append(bad_hex)
        short_ansi = copy.deepcopy(tokens())
        short_ansi["palettes"]["milk"]["ansi"].pop()
        cases.append(short_ansi)
        nameless = copy.deepcopy(tokens())
        del nameless["palettes"]["milk"]["displayName"]
        cases.append(nameless)
        badly_named = copy.deepcopy(tokens())
        badly_named["palettes"] = {"Milk Tea": badly_named["palettes"]["milk"]}
        cases.append(badly_named)
        unknown = copy.deepcopy(tokens())
        unknown["palettes"]["milk"]["glow"] = "#FFFFFF"
        cases.append(unknown)
        extra = copy.deepcopy(tokens())
        extra["mystery"] = {}
        cases.append(extra)
        text = copy.deepcopy(tokens())
        text["radius"]["pill"] = "round"
        cases.append(text)
        for case in cases:
            with self.assertRaises(ValueError):
                validate_tokens(case)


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
        MAC + "WorkspaceWindow.swift",
        ".frame(width: {}) .background(MacTheme.face) .onAppear {{ client.refreshHarnesses(rescan: false)",
        "layout",
        "switchPopoverWidth",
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
    (MAC + "TaskWorkspaceViews.swift", ".padding(.top, {})", "layout", "newTaskSheetTopInset"),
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


class ReferenceFontMetricsTests(unittest.TestCase):
    """The desktop takes the font metrics of the floor report as tokens; the vector holds the same."""

    def test_the_reference_metrics_are_those_the_vector_measures_the_floors_with(self):
        held = json.loads((ROOT / "contracts/vectors/pane-layout.json").read_bytes())
        fonts = held["kindFloors"]["fonts"]
        desktop = tokens()[DESKTOP_SECTION]
        for kind, metric in fonts.items():
            for field, value in metric.items():
                key = f"reference{kind.capitalize()}{field[:1].upper()}{field[1:]}"
                self.assertEqual(desktop[key], value, key)
        referenced = {key for key in desktop if key.startswith("reference")}
        self.assertEqual(len(referenced), 3 * len(fonts))


if __name__ == "__main__":
    unittest.main()
