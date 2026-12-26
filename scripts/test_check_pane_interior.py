from __future__ import annotations

import pathlib
import unittest

from check_pane_interior import INTERIOR_FILES, INTERIOR_TYPES, scan, type_spans, violations
from check_mac_view_colors import code_only

ROOT = pathlib.Path(__file__).resolve().parents[1]


class PaneInteriorGateTests(unittest.TestCase):
    def test_rejects_neumorphic_modifiers_and_shadows(self) -> None:
        source = "\n".join(
            [
                "let a = view.neoWell(radius: 3)",
                "let b = view.neoRaised(radius: 4, elevation: .chip)",
                "let c = view.neoAccent()",
                "let d = Button().buttonStyle(NeoPillButtonStyle())",
                "let e = view.shadow(color: style.shadowDark, radius: 2)",
                "let f = style.well.shadow(.inner(color: style.wellShadow, radius: 3))",
            ]
        )
        self.assertEqual([line for line, _ in violations(source)], [1, 2, 3, 4, 5, 6])

    def test_rejects_colors_outside_the_palette(self) -> None:
        source = "\n".join(
            [
                "let a = Color.white",
                "let b = view.foregroundStyle(.white)",
                "let c = Color(red: 1, green: 1, blue: 1)",
                'let d = palette("#FFFFFF")',
                'let e = palette("#A6B4C880")',
                "let f = NSColor.black",
                "let g = view.background(style.canvas)",
            ]
        )
        self.assertEqual([line for line, _ in violations(source)], [1, 2, 3, 4, 5, 6])

    def test_accepts_a_palette_role_converted_for_appkit(self) -> None:
        source = "\n".join(
            [
                "let a = NSColor(MacTheme.ink)",
                "textView.backgroundColor = NSColor( MacTheme.face )",
                "let b = NSColor(MacTheme.well).withAlphaComponent(0.5)",
                "let c = NSColor(red: 1, green: 1, blue: 1, alpha: 1)",
                "let d = NSColor(chosen)",
                "let e = UIColor.label",
            ]
        )
        self.assertEqual([line for line, _ in violations(source)], [4, 5, 6])

    def test_refuses_a_conversion_that_is_not_exactly_a_palette_role(self) -> None:
        source = "\n".join(
            [
                "let a = NSColor(XMacTheme.ink)",
                "let b = NSColor(MacTheme.ink.opacity(0.5))",
                "let c = NSColor(MacTheme.Fake.white)",
                "let d = NSColor(Color(red: 1, green: 1, blue: 1))",
                "let e = NSColor(",
                "  red: 1, green: 1, blue: 1, alpha: 1)",
                "let f = NSColor(MacTheme.ink); let g = NSColor(red: 1, green: 1, blue: 1, alpha: 1)",
            ]
        )
        self.assertEqual([line for line, _ in violations(source)], [1, 2, 3, 4, 5, 7])

    def test_rejects_implicit_appkit_colors(self) -> None:
        refused = [
            "textView.textColor = .labelColor",
            "layer.backgroundColor = .white",
            "let a = NSColor(MacTheme.ink).blended(withFraction: 0.5, of: .white)",
            "layer.borderColor = CGColor(red: 1, green: 1, blue: 1, alpha: 1)",
            "layer.borderColor = flagged ? .black : .white",
            "draw(color: .red)",
            "let tint: NSColor = .controlAccentColor",
            "let attributes = [NSAttributedString.Key.foregroundColor: .white]",
            "path.fill = .systemRed",
            "layer.shadowColor = .black.withAlphaComponent(0.2)",
            "let tint = #colorLiteral(red: 1, green: 1, blue: 1, alpha: 1)",
            "let tint: NSColor = .init(gray: 0.5, alpha: 1)",
            "draw(.init(white: 1, alpha: 1))",
            "layer.fill = .init(red: 1, green: 0, blue: 0, alpha: 1)",
        ]
        for line in refused:
            self.assertEqual([number for number, _ in violations(line)], [1], line)

    def test_accepts_roles_clear_and_enum_cases_named_like_colors(self) -> None:
        accepted = [
            "textView.textColor = NSColor(MacTheme.ink)",
            "layer.backgroundColor = .clear",
            "[.foregroundColor: NSColor(MacTheme.ink), .backgroundColor: NSColor(MacTheme.well)]",
            "case .blue: MacTheme.agentBlue",
            "if owner.color == .red { mark() }",
            "let font = NSFont.systemFont(ofSize: 12)",
            "label.font = .systemFont(ofSize: 11)",
            "label.textColor = selected ? accentInk : NSColor(MacTheme.ink)",
            "func color(_ role: Role) -> CGColor { layer.color(role) }",
        ]
        for line in accepted:
            self.assertEqual(violations(line), [], line)

    def test_rejects_the_window_chrome_font(self) -> None:
        source = "\n".join(
            [
                "let a = Text(x).font(MacTheme.chrome(MacTheme.TypeScale.small))",
                "let b = Text(x).font(MacTheme.ui(MacTheme.TypeScale.small))",
            ]
        )
        self.assertEqual([line for line, _ in violations(source)], [1])

    def test_ignores_comments_and_ordinary_strings(self) -> None:
        source = "\n".join(
            [
                "// Was .neoWell(radius: 3) with Color.white and \"#FFFFFF\".",
                "/* .shadow(color: x) */",
                'let label = "decade"',
                'let path = "Color.white.shadow("',
            ]
        )
        self.assertEqual(violations(source), [])

    def test_mixed_files_are_checked_only_inside_pane_types(self) -> None:
        source = "\n".join(
            [
                "struct TopBar: View { var body: some View { x.neoRaised() } }",
                "private struct PaneCard: View {",
                "  var body: some View { x.neoWell(radius: 2) }",
                "}",
            ]
        )
        spans = type_spans(code_only(source), ("PaneCard",))
        self.assertEqual([line for line, _ in violations(source, spans)], [3])

    def test_every_guarded_source_exists_and_is_flat(self) -> None:
        for relative in (*INTERIOR_FILES, *INTERIOR_TYPES):
            self.assertTrue((ROOT / relative).is_file(), relative)
        self.assertEqual(scan(ROOT), [])


if __name__ == "__main__":
    unittest.main()
