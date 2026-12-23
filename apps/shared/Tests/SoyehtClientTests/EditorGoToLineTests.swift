#if os(macOS)
  import Testing

  @testable import SoyehtClient

  @Test func aGoToLineEntryNamesALineOnlyWhenItIsAPositiveNumber() {
    #expect(EditorNavigationTarget.line(named: "1") == 0)
    #expect(EditorNavigationTarget.line(named: " 5000 ") == 4_999)
    // More digits than any file has lines is still the end of the file.
    #expect(EditorNavigationTarget.line(named: "99999999999999999999") == .max - 1)
    for entry in ["", "  ", "0", "-3", "+3", "12a", "1.5", "5 000"] {
      #expect(EditorNavigationTarget.line(named: entry) == nil, "\(entry)")
    }
  }

  @MainActor @Test func everyLineOfTheFileIsReachedWhateverPartIsLoaded() async throws {
    let file = try await LargeEditorFile(total: 20_000)
    defer { file.stop() }
    // In turn: past the loaded page, back before it, the last line and a number past it.
    for (entry, line) in [("5000", 4_999), ("1", 0), ("20000", 19_999), ("7000000", 19_999)] {
      let named = try #require(EditorNavigationTarget.line(named: entry))
      try await file.client.goToEditorLine("file-1", line: named)
      let landed = try file.landing()
      #expect(landed.range.length == 0, "\(entry)")
      let shown = landed.text.substring(from: landed.range.location)
      #expect(shown == "line \(line)" || shown.hasPrefix("line \(line)\n"), "\(entry)")
    }
  }

  @MainActor @Test func aLineThatCannotBeReadLeavesTheCaretAlone() async throws {
    // No engine behind it: the read of another page fails.
    let client = EngineClient(socket: "/tmp/sn-editor-unreachable/engine.sock")
    client.acceptEditorRead(largeFilePage(total: 20_000, from: 0))
    await #expect(throws: (any Error).self) {
      try await client.goToEditorLine("file-1", line: 4_999)
    }
    #expect(client.editorNavigationTarget == nil)
  }
#endif
