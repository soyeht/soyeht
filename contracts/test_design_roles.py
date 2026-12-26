"""The palette roles `window` and `track`, and the elevations `flat` and `rail` (ADR 0189)."""

import unittest

import copy
import json
from pathlib import Path

from design_tokens import (
    DERIVED_ROLES,
    KOTLIN_OUTPUT,
    RUST_OUTPUT,
    SWIFT_OUTPUT,
    expand_roles,
    luma,
    render_tokens,
    validate_tokens,
)
from test_design_tokens import tokens

RAW = json.loads((Path(__file__).resolve().parent / "design-tokens.json").read_bytes())


def luminance(color):
    """The WCAG relative luminance of `#RRGGBB`."""

    def channel(index):
        value = int(color[index : index + 2], 16) / 255
        return value / 12.92 if value <= 0.03928 else ((value + 0.055) / 1.055) ** 2.4

    return 0.2126 * channel(1) + 0.7152 * channel(3) + 0.0722 * channel(5)


def contrast(first, second):
    high, low = sorted((luminance(first), luminance(second)), reverse=True)
    return (high + 0.05) / (low + 0.05)


class WindowRoleTests(unittest.TestCase):
    def test_the_roles_are_derived_once_and_never_typed_per_palette(self):
        """The nine themes spell neither role: both come from the generator's `DERIVED_ROLES`, so a
        palette cannot drift from `well` or `shadowLight` by a typo. Only the e-ink page, which has no
        shadows, spells its own."""
        self.assertEqual(DERIVED_ROLES, {"window": "well", "track": "shadowLight"})
        for name, palette in RAW["palettes"].items():
            self.assertTrue(DERIVED_ROLES.keys().isdisjoint(palette), name)
        for name, palette in tokens()["palettes"].items():
            self.assertEqual(palette["window"], palette["well"], name)
            self.assertEqual(palette["track"], palette["shadowLight"], name)
        eink = tokens()["einkPalette"]
        self.assertEqual(eink["window"], eink["canvas"])
        self.assertEqual(eink["track"], eink["well"])

    def test_a_palette_may_spell_a_derived_role_and_a_bad_one_fails(self):
        document = copy.deepcopy(RAW)
        document["palettes"]["milk"]["window"] = "#FFFFFF"
        self.assertEqual(expand_roles(document)["palettes"]["milk"]["window"], "#FFFFFF")
        document["palettes"]["milk"]["window"] = "white"
        with self.assertRaises(ValueError):
            validate_tokens(document)

    def test_the_window_stands_deeper_than_the_pane_on_every_palette(self):
        """Figure and ground (ADR 0189): panes keep `face`, the window is deeper than it by at least
        1.12:1 (the lightest palettes, Milk and Pale Mist, have 1.15 and 1.20; the approved gold has
        1.23, against the 1.09 of `canvas`), and a flat well inside a pane (`canvas`) is not the window."""
        document = tokens()
        for name, palette in document["palettes"].items():
            self.assertGreaterEqual(contrast(palette["face"], palette["window"]), 1.12, name)
            self.assertLess(luminance(palette["window"]), luminance(palette["face"]), name)
            self.assertNotEqual(palette["window"], palette["canvas"], name)

    def test_a_chrome_fill_on_the_window_must_not_be_the_well(self):
        """`well` is the window, so a fill of it on the window disappears: the groove of a gauge and
        the track of a segmented control use `track`, which stands off the window on every palette
        (1.35 or more) and off the arc drawn over it."""
        for name, palette in tokens()["palettes"].items():
            self.assertGreaterEqual(contrast(palette["track"], palette["window"]), 1.3, name)
            self.assertNotEqual(palette["track"], palette["window"], name)
            self.assertGreaterEqual(contrast(palette["ansi"][2], palette["track"]), 1.3, name)
        eink = tokens()["einkPalette"]
        self.assertGreaterEqual(contrast(eink["track"], eink["window"]), 1.3)

    def test_the_words_of_a_card_and_the_focus_ring_can_be_seen_on_every_palette(self):
        """The name on a settings card is `ink` on `canvas` (4.5:1, what text needs). The keyboard
        focus ring is `secondary` on `window`, `canvas` or `face` (3:1, what a control's outline
        needs); `accent` is below that on the `window` of the light palettes."""
        document = tokens()
        for name, palette in {**document["palettes"], "eink": document["einkPalette"]}.items():
            self.assertGreaterEqual(contrast(palette["ink"], palette["canvas"]), 4.5, name)
            for ground in ("window", "canvas", "face"):
                ratio = contrast(palette["secondary"], palette[ground])
                self.assertGreaterEqual(ratio, 3.0, (name, ground))

    def test_only_the_pane_shell_the_rail_and_the_floating_surfaces_are_raised(self):
        """`flat` has no offset and no blur. The raised elevations are the active rail item, the task
        card, the sheet panel and the usage balloon, besides the shell."""
        elevation = tokens()["elevation"]
        self.assertEqual(elevation["flat"], {"offset": 0, "blur": 0})
        self.assertEqual(elevation["rail"], elevation["chip"])
        self.assertEqual(tokens()["paneShell"]["shadowOffset"], 5)
        self.assertEqual(tokens()["paneShell"]["shadowBlur"], 10)
        outputs = render_tokens(tokens())
        self.assertIn("public static let flat = Elevation(", outputs[SWIFT_OUTPUT])
        self.assertIn("pub const FLAT: Elevation", outputs[RUST_OUTPUT])
        self.assertIn("val flat = Shadow(0.0f, 0.0f, 0.0f, 0.0f)", outputs[KOTLIN_OUTPUT])

    def test_every_client_has_the_roles(self):
        outputs = render_tokens(tokens())
        for name, palette in tokens()["palettes"].items():
            self.assertIn(f'window: "{palette["window"]}"', outputs[SWIFT_OUTPUT], name)
            self.assertIn(f'track: "{palette["track"]}"', outputs[SWIFT_OUTPUT], name)
        self.assertIn("window: 0xD8A652,", outputs[RUST_OUTPUT])
        self.assertIn("track: 0xFFCA73,", outputs[RUST_OUTPUT])
        self.assertIn("window = 0xFFD8A652,", outputs[KOTLIN_OUTPUT])
        self.assertIn("track = 0xFFFFCA73,", outputs[KOTLIN_OUTPUT])


class CastRoleTests(unittest.TestCase):
    """`cast` is what floating surfaces cast and the scrim dims with (ADR 0191): computed once by the
    generator, never typed per palette, and read by every client."""

    def test_it_is_the_ink_on_a_light_palette_and_the_well_on_a_dark_one(self):
        for name, palette in RAW["palettes"].items():
            self.assertNotIn("cast", palette, name)
        every = {**tokens()["palettes"], "eink": tokens()["einkPalette"]}
        for name, palette in every.items():
            dark = luma(palette["ink"]) >= luma(palette["face"])
            self.assertEqual(palette["cast"], palette["well"] if dark else palette["ink"], name)
            # The clients tell a dark palette by `cast != ink`, so ink and well must differ.
            self.assertNotEqual(palette["ink"], palette["well"], name)
            self.assertLess(luma(palette["cast"]), luma(palette["face"]), name)
        self.assertEqual(tokens()["palettes"]["deepHarbor"]["cast"], "#13313A")
        self.assertEqual(tokens()["palettes"]["milk"]["cast"], tokens()["palettes"]["milk"]["ink"])

    def test_every_client_has_the_role(self):
        outputs = render_tokens(tokens())
        for name, palette in tokens()["palettes"].items():
            self.assertIn(f'cast: "{palette["cast"]}"', outputs[SWIFT_OUTPUT], name)
        self.assertIn("cast: 0x13313A,", outputs[RUST_OUTPUT])
        self.assertIn("cast = 0xFF13313A,", outputs[KOTLIN_OUTPUT])


if __name__ == "__main__":
    unittest.main()
