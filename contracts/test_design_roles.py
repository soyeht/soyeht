"""The palette role `window` and the elevations `flat` and `rail` (ADR 0189)."""

import unittest

from design_tokens import KOTLIN_OUTPUT, RUST_OUTPUT, SWIFT_OUTPUT, render_tokens
from test_design_tokens import tokens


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
    def test_the_window_stands_deeper_than_the_pane_on_every_palette(self):
        """Figure and ground (ADR 0189): panes keep `face`, the window is deeper than it by at least
        1.12:1 (the lightest palettes, Milk and Pale Mist, have 1.15 and 1.20; the approved gold
        has 1.23, against the 1.09 of `canvas`), and a flat well inside a pane (`canvas`) is not the window."""
        document = tokens()
        for name, palette in document["palettes"].items():
            step = contrast(palette["face"], palette["window"])
            self.assertGreaterEqual(step, 1.12, name)
            self.assertLess(luminance(palette["window"]), luminance(palette["face"]), name)
            self.assertNotEqual(palette["window"], palette["canvas"], name)
        eink = document["einkPalette"]
        self.assertEqual(eink["window"], eink["canvas"])

    def test_only_the_pane_shell_the_rail_and_the_floating_surfaces_are_raised_by_default(self):
        """`flat` is the helpers' default: no offset and no blur. The raised elevations are the
        active rail item, the task card, the sheet panel and the usage balloon, besides the shell."""
        elevation = tokens()["elevation"]
        self.assertEqual(elevation["flat"], {"offset": 0, "blur": 0})
        self.assertEqual(elevation["rail"], elevation["chip"])
        self.assertEqual(tokens()["paneShell"]["shadowOffset"], 5)
        self.assertEqual(tokens()["paneShell"]["shadowBlur"], 10)
        outputs = render_tokens(tokens())
        self.assertIn("public static let flat = Elevation(", outputs[SWIFT_OUTPUT])
        self.assertIn("pub const FLAT: Elevation", outputs[RUST_OUTPUT])
        self.assertIn("val flat = Shadow(0.0f, 0.0f, 0.0f, 0.0f)", outputs[KOTLIN_OUTPUT])

    def test_every_client_has_the_window_role(self):
        outputs = render_tokens(tokens())
        for name, palette in tokens()["palettes"].items():
            self.assertIn(f'window: "{palette["window"]}"', outputs[SWIFT_OUTPUT], name)
        self.assertIn("window: 0xD8A652,", outputs[RUST_OUTPUT])
        self.assertIn("window = 0xFFD8A652,", outputs[KOTLIN_OUTPUT])


if __name__ == "__main__":
    unittest.main()
