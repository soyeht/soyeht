import unittest

from check_mac_questions import FILE_PANELS, HOME, repository_files, violations

ROOT = """
struct App: SwiftUI.App {
  var body: some Scene {
    Window("Soyeht", id: "main") {
      content
        .alert("Ask", isPresented: $asking) { Button("OK") {} }
        .questionsNeverHoldQuit()
    }
  }
}
"""
ROOT_PATH = "apps/mac/Sources/App.swift"


class MacQuestionsTests(unittest.TestCase):
    def test_accepts_the_one_path(self) -> None:
        files = {
            ROOT_PATH: ROOT,
            "apps/mac/Sources/Panel.swift": (
                "content.appSheet(isPresented: $shown) { Text(1) }\n"
                ".confirmationDialog(title, isPresented: $asking) {}\n"
                "guard panel.runModalLettingQuit() == .OK else { return }\n"
                "// .sheet( NSAlert runModal() in a comment\n"
                'let words = "panel.runModal()"\n'
            ),
            HOME: "sheet(item: item) {}\nreturn runModal()\nNSHostingView\n",
        }
        self.assertEqual(violations(files), [])

    def test_rejects_every_way_around_it(self) -> None:
        for line in (
            "body.sheet(isPresented: $shown) { Text(1) }",
            "body.sheet (item: $item) { Text($0.name) }",
            "window.beginSheet(panel) { _ in }",
            "alert.beginSheetModal(for: window) { _ in }",
            "window.beginCriticalSheet(panel)",
            "let alert = NSAlert()",
            "guard panel.runModal() == .OK else { return }",
            "let host = NSHostingView(rootView: view)",
            "let host = NSHostingController(rootView: view)",
            "body.dialogPreventsAppTermination(true)",
            "body.presentationPreventsAppTermination(nil)",
            "window.preventsApplicationTerminationWhenModal = true",
        ):
            files = {ROOT_PATH: ROOT, "apps/shared/Sources/SoyehtClient/View.swift": line}
            found = violations(files)
            self.assertTrue(found, line)
            self.assertIn("View.swift:1", found[0], line)

    def test_accepts_only_the_listed_file_panels(self) -> None:
        listed = next(iter(FILE_PANELS))
        panel = "body.fileImporter(isPresented: $choosing) { _ in }\n"
        self.assertEqual(violations({ROOT_PATH: ROOT, listed: panel}), [])
        for path, source, line in (
            ("apps/mac/Sources/Panel.swift", panel, 1),
            ("apps/mac/Sources/Panel.swift", "body.fileExporter(isPresented: $saving) {}", 1),
            ("apps/mac/Sources/Panel.swift", "body.fileMover(isPresented: $moving) {}", 1),
            (listed, panel + panel, 2),
        ):
            found = violations({ROOT_PATH: ROOT, path: source})
            self.assertEqual(len(found), 1, source)
            self.assertIn(f"{path}:{line}:", found[0], source)

    def test_rejects_a_scene_without_the_root_rule(self) -> None:
        files = {ROOT_PATH: ROOT, "apps/mac/Sources/Extra.swift": "Settings { Preferences() }"}
        found = violations(files)
        self.assertEqual(len(found), 1)
        self.assertIn("2 scene(s) and 1", found[0])

    def test_rejects_a_question_after_the_root_rule(self) -> None:
        files = {ROOT_PATH: ROOT.replace("Quit()\n", 'Quit()\n        .alert("Late") {}\n')}
        found = violations(files)
        self.assertEqual(len(found), 1)
        self.assertIn("outside it", found[0])

    def test_the_repository_passes(self) -> None:
        files = repository_files()
        self.assertIn(HOME, files)
        self.assertEqual(violations(files), [])


if __name__ == "__main__":
    unittest.main()
