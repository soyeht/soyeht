from __future__ import annotations

import pathlib
import tempfile
import unittest
from unittest import mock

import check_floating_surfaces
from check_floating_surfaces import ALLOWED, VIEWS, scan, violations

ROOT = pathlib.Path(__file__).resolve().parents[1]
RAISED = "let a = neo::raised(palette, radius::CARD, elevation::PANEL);\n"
FLAT = "let a = neo::floating(palette, Float::Menu, radius::CARD);\n"


def tree(files: dict[str, str]) -> pathlib.Path:
    root = pathlib.Path(tempfile.mkdtemp())
    (root / VIEWS).mkdir(parents=True)
    for name, source in files.items():
        (root / VIEWS / name).write_text(source, encoding="utf-8")
    return root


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
                "let h = neo::raised_shadows(palette, elevation::RAIL);",
                "let i = raised(palette, radius::CARD, elevation::PANEL);",
                "use crate::neo::{self, raised};",
                "use crate::neo::{floating, well as inset};",
                "let j = view.paneWell(radius: 3)",
            ]
        )
        self.assertEqual(violations(source), [1, 2, 3, 4, 5, 6, 8, 9, 10, 11, 12])

    def test_ignores_comments(self) -> None:
        source = "// Was neo::raised and field_well.\n/// raised_chip\nlet x = 1;\n"
        self.assertEqual(violations(source), [])

    def test_a_new_file_of_the_views_is_read_without_being_listed(self) -> None:
        root = tree({"new_popover.rs": RAISED, "flat.rs": FLAT})
        with mock.patch.dict(check_floating_surfaces.ALLOWED, {}, clear=True):
            problems = scan(root)
        self.assertEqual(
            problems,
            [f"{VIEWS}/new_popover.rs:1: raised or inset surface in a floating surface"],
        )

    def test_an_allowed_file_may_be_raised(self) -> None:
        root = tree({"top_bar.rs": RAISED})
        allowed = {f"{VIEWS}/top_bar.rs": "rests on the window"}
        with mock.patch.dict(check_floating_surfaces.ALLOWED, allowed, clear=True):
            self.assertEqual(scan(root), [])

    def test_a_flat_file_left_in_the_allowlist_fails(self) -> None:
        """The allowlist shrinks: an entry whose file is flat has to go."""
        root = tree({"top_bar.rs": FLAT})
        allowed = {f"{VIEWS}/top_bar.rs": "rests on the window"}
        with mock.patch.dict(check_floating_surfaces.ALLOWED, allowed, clear=True):
            problems = scan(root)
        self.assertEqual(len(problems), 1)
        self.assertIn("is flat now; remove it from ALLOWED", problems[0])

    def test_a_function_allowed_in_a_file_does_not_allow_the_rest_of_it(self) -> None:
        source = (
            "pub fn top_bar_button() -> Div {\n    neo::raised(palette)\n}\n\n"
            "fn popover() -> Div {\n    neo::raised(palette)\n}\n"
        )
        root = tree({"ui.rs": source})
        allowed = {f"{VIEWS}/ui.rs::top_bar_button": "the top bar's button"}
        with mock.patch.dict(check_floating_surfaces.ALLOWED, allowed, clear=True):
            self.assertEqual(
                scan(root),
                [f"{VIEWS}/ui.rs:6: raised or inset surface in a floating surface"],
            )
        flat = tree({"ui.rs": "pub fn top_bar_button() -> Div {\n    face(palette)\n}\n"})
        with mock.patch.dict(check_floating_surfaces.ALLOWED, allowed, clear=True):
            self.assertIn("is flat now", scan(flat)[0])

    def test_a_missing_allowed_file_fails(self) -> None:
        root = tree({})
        allowed = {f"{VIEWS}/gone.rs": "was a resting surface"}
        with mock.patch.dict(check_floating_surfaces.ALLOWED, allowed, clear=True):
            self.assertIn("allowed file not found", scan(root)[0])

    def test_every_listed_mac_file_exists(self) -> None:
        for relative in check_floating_surfaces.MAC_FILES:
            self.assertTrue((ROOT / relative).is_file(), relative)

    def test_the_repository_is_clean_and_every_allowed_file_has_a_reason(self) -> None:
        self.assertEqual(scan(ROOT), [])
        for relative, reason in ALLOWED.items():
            self.assertTrue((ROOT / relative.split("::")[0]).is_file(), relative)
            self.assertTrue(reason.strip(), relative)


if __name__ == "__main__":
    unittest.main()
