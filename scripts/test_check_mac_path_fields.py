import unittest

from check_mac_path_fields import unguarded, violations


GUARDED = """
TextField("Name (a, b)", text: $name).floatingField()
  .keepsHostPathsOut(of: $name, for: client)
TextEditor(text: $body)
  .font(font) { nested() }
  .overlay(alignment: .top) {
    Text("TextField(text: $inside) is only words")
  }
  .keepsHostPathsOut(of: $body, for: client) { attachments.attach(urls: $0) }
SecureField(text: $key, prompt: Text("Key")) { Text("Key") }
  #if os(macOS)
    .modifier(Paste())
  #endif
  .keepsHostPathsOut(of: $key, for: client)
TextField(
  field.title, text: value
)
// TextField("", text: $commented)
/* TextEditor(text: $block) */
.keepsHostPathsOut(of: value, for: client)
"""


class MacPathFieldTests(unittest.TestCase):
    def test_accepts_a_field_that_guards_its_own_binding(self) -> None:
        self.assertEqual(unguarded(GUARDED), [])

    def test_finds_a_field_with_no_guard_or_the_guard_of_another_binding(self) -> None:
        source = """
TextField("", text: $first)
  .lineLimit(1)
TextEditor(text: $second).keepsHostPathsOut(of: $first, for: client)
VStack {
  SecureField("", text: $third)
}
.keepsHostPathsOut(of: $third, for: client)
TextField("Width", value: $width, format: .number)
let label = "}"; TextField(label, text: $fourth)
AvatarTextField(text: $fifth)
"""
        self.assertEqual(
            unguarded(source),
            [
                (2, "TextField", "$first"),
                (4, "TextEditor", "$second"),
                (6, "SecureField", "$third"),
                (9, "TextField", "$width"),
                (10, "TextField", "$fourth"),
            ],
        )

    def test_holds_a_search_field_to_the_guard_and_refuses_an_appkit_field(self) -> None:
        self.assertEqual(
            unguarded(
                "List {}.searchable(text: $query).keepsHostPathsOut(of: $query, for: client)\n"
                'let label = NSTextField(labelWithString: "words")\n'
                "let found = view as? NSTextField\n"
            ),
            [],
        )
        source = """
List {}
  .searchable(text: $query, prompt: "Find")
let field = NSTextField(string: "")
let search = NSSearchField()
final class NameField: NSTextField {}
"""
        self.assertEqual(
            unguarded(source),
            [
                (3, "searchable", "$query"),
                (4, "NSTextField", "NSTextField"),
                (5, "NSSearchField", "NSSearchField"),
                (6, "NSTextField", "NSTextField"),
            ],
        )

    def test_the_allowlist_covers_exactly_the_fields_it_counts_and_says_why(self) -> None:
        files = {"apps/mac/Sources/A.swift": 'TextField("", text: $query)\n'}
        entry = {"file": "apps/mac/Sources/A.swift", "binding": "$query", "fields": 1,
                 "reason": "a filter"}
        self.assertEqual(violations(files, [entry]), [])
        self.assertIn("apps/mac/Sources/A.swift:1: TextField", violations(files, [])[0])
        # A second field of the same name is not covered by the entry of the first.
        twice = {name: source * 2 for name, source in files.items()}
        self.assertEqual(len(violations(twice, [entry])), 3)
        self.assertIn("1 fields listed, 0 found", violations({}, [entry])[0])
        self.assertIn("without a reason", violations(files, [{**entry, "reason": " "}])[0])
        self.assertIn("listed twice", violations(files, [entry, entry])[0])


if __name__ == "__main__":
    unittest.main()
