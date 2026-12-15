from __future__ import annotations

import pathlib
import unittest

from check_floating_surfaces import ALLOWED, FILES, MAC_FILES, scan, violations

ROOT = pathlib.Path(__file__).resolve().parents[1]


class FloatingSurfaceGateTests(unittest.TestCase):
    def test_rejects_raised_and_inset_helpers(self) -> None:
        source = "\n".join(
            [
                "let a = neo::raised(palette, radius::CARD, elevation::PANEL);",
                "let b = neo::well(palette, radius::CONTROL, depth);",
                "let c = raised_chip(palette, glyph, size, label, None);",
                "let d = field_well(palette, &field, height);",
                "let e = view.neoRaised(radius: 4, elevation: .chip)",
                "let f = view.neoWell(radius: 3)",
                "let g = neo::floating(palette, Float::Menu, radius::CONTROL);",
                "let h = view.paneWell(radius: 3)",
            ]
        )
        self.assertEqual(violations(source), [1, 2, 3, 4, 5, 6, 8])

    def test_ignores_comments(self) -> None:
        source = "// Was neo::raised and field_well.\n/// raised_chip\nlet x = 1;\n"
        self.assertEqual(violations(source), [])

    def test_a_flat_file_left_in_the_allowlist_fails(self) -> None:
        """The allowlist shrinks: an entry whose file is flat has to go."""
        flat = next(iter(FILES))
        self.assertTrue((ROOT / flat).is_file())
        self.assertEqual(violations((ROOT / flat).read_text(encoding="utf-8")), [])

    def test_every_listed_file_exists_and_the_repository_is_clean(self) -> None:
        for relative in (*FILES, *MAC_FILES, *ALLOWED):
            self.assertTrue((ROOT / relative).is_file(), relative)
        self.assertEqual(scan(ROOT), [])

    def test_every_allowed_file_has_a_reason(self) -> None:
        for relative, reason in ALLOWED.items():
            self.assertTrue(reason.strip(), relative)


if __name__ == "__main__":
    unittest.main()
