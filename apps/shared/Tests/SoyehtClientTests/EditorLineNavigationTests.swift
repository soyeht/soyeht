#if os(macOS)
  import Testing

  @testable import SoyehtClient

  @MainActor @Test func goToALineOfTheLoadedPageNamesItWithoutReading() async throws {
    let file = try await LargeEditorFile(total: 20_000)
    defer { file.stop() }
    try await file.client.goToEditorLine("file-1", line: 499)
    #expect(file.readsFrom.isEmpty)
    let landed = try file.landing()
    #expect(landed.text.substring(from: landed.range.location).hasPrefix("line 499\n"))
  }

  /// The view renders a page as soon as it is read: the line is already named by then.
  @MainActor @Test func goToALinePastTheLoadedPageReadsItAndLandsThere() async throws {
    let file = try await LargeEditorFile(total: 20_000)
    defer { file.stop() }
    let seen = file.lineNamedAtTheNextPage()
    try await file.client.goToEditorLine("file-1", line: 19_998)
    #expect(seen.line == 19_998)
    #expect(file.readsFrom == [19_498])
    let landed = try file.landing()
    #expect(landed.text.substring(from: landed.range.location).hasPrefix("line 19998\n"))
  }

  /// Go to Symbol names a line and a column.
  @MainActor @Test func aSymbolPastTheLoadedPageIsReachedAtItsColumn() async throws {
    let file = try await LargeEditorFile(total: 20_000)
    defer { file.stop() }
    try await file.client.goToEditorLine("file-1", line: 5_000, column: 5)
    let landed = try file.landing()
    #expect(landed.text.substring(from: landed.range.location).hasPrefix("5000\n"))
  }

  @MainActor @Test func goToALinePastTheEndIsTheLastLine() async throws {
    let file = try await LargeEditorFile(total: 20_000)
    defer { file.stop() }
    try await file.client.goToEditorLine("file-1", line: 900_000, column: 4)
    let landed = try file.landing()
    #expect(landed.target.position.line == 19_999)
    #expect(landed.text.substring(from: landed.range.location) == " 19999")
  }
#endif
