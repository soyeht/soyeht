#if os(macOS)
  import Testing

  @testable import SoyehtClient

  @Test func aGoToLineEntryNamesALineOnlyWhenItIsAPositiveNumber() {
    #expect(EditorNavigationTarget.line(named: "1") == 0)
    #expect(EditorNavigationTarget.line(named: " 5000 ") == 4_999)
    // More digits than any file has lines is still the end of the file.
    #expect(EditorNavigationTarget.line(named: "99999999999999999999") == UInt32.max - 1)
    for entry in ["", "  ", "0", "-3", "+3", "12a", "1.5", "5 000"] {
      #expect(EditorNavigationTarget.line(named: entry) == nil, "\(entry)")
    }
  }

  @Test func thePaletteSaysWhereReturnWillGo() {
    let say = { EditorNavigationTarget.preview(of: $0, lineCount: 20_000) }
    #expect(say("5000") == "Go to line 5000")
    #expect(say(" 20000 ") == "Go to line 20000")
    #expect(say("999999") == "Go to the last line, 20000")
    #expect(say("99999999999999999999") == "Go to the last line, 20000")
    for entry in ["0", "-3", "12:5", "abc", "5 000"] {
      #expect(say(entry) == "Enter a line number in an open editor file", "\(entry)")
    }
    #expect(say("") == nil && say("  ") == nil)
    // Without the length there is nothing to clamp to.
    #expect(EditorNavigationTarget.preview(of: "999999", lineCount: nil) == "Go to line 999999")
    #expect(
      EditorNavigationTarget.preview(of: "3", lineCount: 0) == "Go to the last line, 1")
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
#endif
