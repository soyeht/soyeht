import copy
import json
import re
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
ROOT = Path(__file__).resolve().parent.parent


def tokens():
    """The token file with its derived roles (`window`, `track`) filled in, as the generator reads it."""
    return expand_roles(json.loads((ROOT / "contracts/design-tokens.json").read_bytes()))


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
    "wellShadow wellRim track cast selection presentationLetterbox"
).split()


def resolved(palette):
    ansi = palette["ansi"]
    colors = {key: value for key, value in palette.items() if key != "displayName"}
    return colors | {role: palette.get(role, ansi[slot]) for role, slot in FALLBACKS.items()}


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
        again = render_tokens({**document, DEFAULT_PALETTE: "deepHarbor"})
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
