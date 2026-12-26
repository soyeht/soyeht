#!/usr/bin/env python3
"""Keep the approved pane interior flat and palette-only.

The pane shell is the only neumorphic surface (`paneShell()` on the Mac). Inside a pane the
approved design ("Interior da pane · APROVADO", design/soyeht-desktop.pen) is flat: no raised
or inset shadows, every color is a palette role and the interface face is Inter. This gate
rejects neumorphic modifiers, shadows, literal colors and the window chrome font in the pane
interior sources.
"""

from __future__ import annotations

import pathlib
import re
import sys

from check_mac_view_colors import SYSTEM_COLOR, code_only

# Whole files that draw only pane interiors.
INTERIOR_FILES = (
    "apps/shared/Sources/SoyehtClient/AgentComposer.swift",
    "apps/shared/Sources/SoyehtClient/AgentComposerAttachmentViews.swift",
    "apps/shared/Sources/SoyehtClient/AgentComposerControlViews.swift",
    "apps/shared/Sources/SoyehtClient/AgentConversation.swift",
    "apps/shared/Sources/SoyehtClient/AgentConversationCards.swift",
    "apps/shared/Sources/SoyehtClient/AgentConversationStyle.swift",
    "apps/shared/Sources/SoyehtClient/MarkdownCodeBlock.swift",
    "apps/shared/Sources/SoyehtClient/MarkdownViews.swift",
    "apps/shared/Sources/SoyehtClient/AgentPermissionModeMenu.swift",
    "apps/shared/Sources/SoyehtClient/AgentAccountPanel.swift",
    "apps/shared/Sources/SoyehtClient/AgentSignInCard.swift",
    "apps/shared/Sources/SoyehtClient/AgentPaneColumn.swift",
    "apps/shared/Sources/SoyehtClient/AgentPaneTickerView.swift",
    "apps/shared/Sources/SoyehtClient/AgentSubagents.swift",
    "apps/shared/Sources/SoyehtClient/FileNoticeBanners.swift",
    "apps/shared/Sources/SoyehtClient/AvatarPaneControls.swift",
    "apps/shared/Sources/SoyehtClient/FilePathLinks.swift",
    "apps/shared/Sources/SoyehtClient/HostFileText.swift",
    "apps/shared/Sources/SoyehtClient/PermissionPresentationView.swift",
    "apps/shared/Sources/SoyehtClient/PaneInteriorControls.swift",
    "apps/shared/Sources/SoyehtClient/PaneStatePresentation.swift",
    "apps/shared/Sources/SoyehtClient/SlashCompletionList.swift",
    "apps/shared/Sources/SoyehtClient/UsagePresentation.swift",
    "apps/mac/Sources/AgentHarnessPicker.swift",
    "apps/mac/Sources/AgentHarnessSwitchPicker.swift",
    "apps/mac/Sources/PaneHarnessControl.swift",
    "apps/mac/Sources/AgentMessageFlowViews.swift",
    "apps/mac/Sources/HarnessLoadStateRow.swift",
    "apps/mac/Sources/HarnessRaceViews.swift",
    "apps/mac/Sources/EditorFindBar.swift",
    "apps/mac/Sources/EditorHistoryViews.swift",
    "apps/mac/Sources/EditorLineGutter.swift",
    "apps/mac/Sources/EditorMarkdownPreview.swift",
    "apps/mac/Sources/EditorNativeViewport.swift",
    "apps/mac/Sources/EditorNavigationPalette.swift",
    "apps/mac/Sources/EditorPaneView.swift",
    "apps/mac/Sources/EditorProjectPanel.swift",
    "apps/mac/Sources/EditorStatusBar.swift",
    "apps/mac/Sources/EditorTabBar.swift",
    "apps/mac/Sources/EditorTextView.swift",
    "apps/mac/Sources/MacAvatarStage.swift",
    "apps/mac/Sources/MoveArrivalCardView.swift",
    "apps/mac/Sources/MoveRecordCardView.swift",
    "apps/mac/Sources/PaneAutomationControls.swift",
    "apps/mac/Sources/PaneTabStrip.swift",
    "apps/mac/Sources/PaneCard.swift",
    "apps/mac/Sources/PaneCardHeader.swift",
    "apps/mac/Sources/PaneCardBody.swift",
    "apps/mac/Sources/PaneExperimentCapture.swift",
    "apps/mac/Sources/PaneModeChip.swift",
    "apps/mac/Sources/NewPaneSheet.swift",
    "apps/mac/Sources/TaskBoardViews.swift",
    "apps/mac/Sources/TaskListViews.swift",
    "apps/mac/Sources/TaskRows.swift",
    "apps/mac/Sources/TaskToolbarViews.swift",
    "apps/mac/Sources/TaskWorkspaceViews.swift",
    "apps/mac/Sources/Web/WebElementPicker.swift",
    "apps/mac/Sources/Web/WebPaneSurface.swift",
    "apps/mac/Sources/Web/WebWorkspace.swift",
    "apps/mac/Sources/ScreenplayViewport.swift",
    "apps/mac/Sources/WritingBeatBoardPane.swift",
    "apps/mac/Sources/WritingImageSupport.swift",
    "apps/mac/Sources/WritingPaneChrome.swift",
    "apps/mac/Sources/WritingPresentationPane.swift",
    "apps/mac/Sources/WritingScreenplayPane.swift",
    "apps/mac/Sources/WritingSlideShow.swift",
    "apps/mac/Sources/WritingTextPane.swift",
    "apps/mac/Sources/WritingTextViewSupport.swift",
    "apps/mac/Sources/WritingTextViewport.swift",
)
# Files that mix window chrome with pane interiors: only these types are pane interiors.
# No file does today; a type listed here is looked up by name in its file.
INTERIOR_TYPES: dict[str, tuple[str, ...]] = {}

NEUMORPHIC = re.compile(
    r"\.neoRaised\s*\(|\.neoWell\s*\(|\.neoAccent\s*\(|\bNeoPillButtonStyle\b"
    r"|\.shadow\s*\(|\.inner\s*\(\s*color"
)
# A palette role handed to AppKit or UIKit (`NSColor(MacTheme.ink)`) is still that role.
ROLE_CONVERSION = r"\s*MacTheme\.\w+\s*\)"
RAW_COLOR = re.compile(
    rf"\bColor\s*\(|\b(?:NS|UI)Color\s*(?:\.|\((?!{ROLE_CONVERSION}))"
    rf"|\bColor\s*\.\s*{SYSTEM_COLOR}\b"
    rf"|\.(?:foregroundStyle|foregroundColor|background|fill|stroke|tint|border)"
    rf"\s*\(\s*\.{SYSTEM_COLOR}\b"
)
# AppKit takes a colour as an implicit member (`.labelColor`, `= .white`), which names no type.
# IMPLICIT_COLOR sees a system colour name wherever it stands, but a plain colour name only when it
# is assigned to something named a colour (a ternary on that line included) or passed with the label
# `of:` or `...color:`, so that an enum case of the same name (`case .blue`, `== .red`) passes. It
# also sees `CGColor`, `#colorLiteral` and `.init(gray:`, `.init(white:`, `.init(red:`. `.clear`
# passes.
# Known holes: a bare colour returned from a function or a computed property; a ternary branch after
# a label, or after a condition that holds `=`; a positional argument (`setFill(.white)`); a
# subscript target (`attrs[.foregroundColor] = .white`); an array of colours; a ternary whose `?`
# ends the line.
SYSTEM_APPKIT_COLOR = (
    r"(?:(?:label|secondaryLabel|tertiaryLabel|quaternaryLabel|text|textBackground|selectedText"
    r"|selectedTextBackground|control|controlBackground|controlText|controlAccent|disabledControlText"
    r"|windowBackground|windowFrameText|underPageBackground|separator|grid|link|placeholderText"
    r"|selectedContentBackground|unemphasizedSelectedContentBackground|keyboardFocusIndicator"
    r"|findHighlight|headerText|selectedMenuItemText)Color"
    r"|system(?:Red|Green|Blue|Orange|Yellow|Brown|Pink|Purple|Gray|Teal|Indigo|Mint|Cyan|Fill"
    r"|Background)|(?:secondary|tertiary)SystemBackground)"
)
PLAIN_COLOR = (
    r"(?:black|white|gray|lightGray|darkGray|red|green|blue|cyan|magenta|yellow|orange|purple|pink"
    r"|brown|teal|indigo|mint)"
)
IMPLICIT_COLOR = re.compile(
    rf"(?<![\w)\]}}>?!])\.{SYSTEM_APPKIT_COLOR}\b"
    # Assigned to something named a colour, a ternary's branches included.
    rf"|[Cc]olor\w*\??[ \t]*=(?!=)[ \t]*(?:[^\n=]*?[?:][ \t]*)?\.{PLAIN_COLOR}\b"
    # Passed as a colour: `color: .red`, `blended(withFraction: 0.5, of: .white)`.
    rf"|(?:\bof|[Cc]olor)\s*:\s*\.{PLAIN_COLOR}\b"
    r"|\bCGColor\s*[(.]"
    r"|#colorLiteral\s*\("
    r"|\.init\s*\(\s*(?:gray|white|red)\s*:"
)
HEX_LITERAL = re.compile(r'"#[0-9A-Fa-f]{6}(?:[0-9A-Fa-f]{2})?"')
# The interior speaks Inter (`MacTheme.ui`); Nunito (`MacTheme.chrome`) stays in the window chrome.
CHROME_FONT = re.compile(r"\bMacTheme\.chrome\s*\(")
TYPE_DECLARATION = r"(?:struct|final\s+class|class|enum|extension)\s+{name}\b[^{{]*\{{"


def strip_comments(source: str) -> str:
    """Blank comments but keep string literals, so a hex string stays visible."""
    result = list(source)
    index = 0
    quote: str | None = None
    while index < len(source):
        pair = source[index : index + 2]
        if quote:
            if source.startswith(quote, index) and source[index - 1] != "\\":
                index += len(quote)
                quote = None
                continue
            index += 1
        elif source.startswith('"""', index) or source[index] == '"':
            quote = '"""' if source.startswith('"""', index) else '"'
            index += len(quote)
        elif pair in ("//", "/*"):
            end = source.find("\n" if pair == "//" else "*/", index + 2)
            end = len(source) if end < 0 else end + (0 if pair == "//" else 2)
            for position in range(index, end):
                if source[position] != "\n":
                    result[position] = " "
            index = end
        else:
            index += 1
    return "".join(result)


def type_spans(code: str, names: tuple[str, ...]) -> list[tuple[int, int]]:
    spans: list[tuple[int, int]] = []
    for name in names:
        match = re.search(TYPE_DECLARATION.format(name=re.escape(name)), code)
        if match is None:
            spans.append((-1, -1))
            continue
        depth = 0
        for index in range(match.end() - 1, len(code)):
            if code[index] == "{":
                depth += 1
            elif code[index] == "}":
                depth -= 1
                if depth == 0:
                    spans.append((match.start(), index + 1))
                    break
    return spans


def violations(source: str, spans: list[tuple[int, int]] | None = None) -> list[tuple[int, str]]:
    code = code_only(source)
    with_strings = strip_comments(source)
    found = [(m.start(), "neumorphic shadow inside a pane") for m in NEUMORPHIC.finditer(code)]
    found += [(m.start(), "color outside the palette roles") for m in RAW_COLOR.finditer(code)]
    found += [
        (m.start(), "color outside the palette roles") for m in IMPLICIT_COLOR.finditer(code)
    ]
    found += [(m.start(), "window chrome font inside a pane") for m in CHROME_FONT.finditer(code)]
    found += [
        (m.start(), "literal hex color") for m in HEX_LITERAL.finditer(with_strings)
    ]
    if spans is not None:
        found = [item for item in found if any(start <= item[0] < end for start, end in spans)]
    return sorted({(source.count("\n", 0, offset) + 1, reason) for offset, reason in found})


def scan(root: pathlib.Path = pathlib.Path(".")) -> list[str]:
    problems: list[str] = []
    for relative in INTERIOR_FILES:
        path = root / relative
        if path.is_file():
            for line, reason in violations(path.read_text(encoding="utf-8")):
                problems.append(f"{relative}:{line}: {reason}")
    for relative, names in INTERIOR_TYPES.items():
        path = root / relative
        if not path.is_file():
            continue
        source = path.read_text(encoding="utf-8")
        spans = type_spans(code_only(source), names)
        for name, span in zip(names, spans):
            if span == (-1, -1):
                problems.append(f"{relative}: pane interior type {name} not found")
        for line, reason in violations(source, [span for span in spans if span[0] >= 0]):
            problems.append(f"{relative}:{line}: {reason}")
    return problems


def main() -> int:
    problems = scan()
    for problem in problems:
        print(f"pane interior: {problem}; use paneShell, paneCard, paneWell or palette roles")
    return 1 if problems else 0


if __name__ == "__main__":
    sys.exit(main())
