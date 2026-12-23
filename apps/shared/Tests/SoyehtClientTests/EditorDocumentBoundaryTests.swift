#if os(macOS)
  import Foundation
  import SoyehtProtocol
  import Testing

  @testable import SoyehtClient

  private func selection(line: UInt32) -> SoyehtProtocol.TextRange {
    let caret = TextPosition(line: line, column: 0)
    return SoyehtProtocol.TextRange(start: caret, end: caret)
  }

  @Test func theTextHeldReachesAnEndOfTheFileOnlyWhenItHoldsThatLine() {
    let middle = largeFilePage(total: 20_000, from: 4_000)
    #expect(!EditorDocumentBoundary.start.isHeld(by: middle))
    #expect(!EditorDocumentBoundary.end.isHeld(by: middle))
    let whole = largeFilePage(total: 30, from: 0)
    #expect(EditorDocumentBoundary.start.isHeld(by: whole))
    #expect(EditorDocumentBoundary.end.isHeld(by: whole))
    #expect(EditorDocumentBoundary.end.isHeld(by: largeFilePage(total: 20_000, from: 18_000)))
  }

  @MainActor @Test func theEndAndThenTheStartOfAFileAreReadAndReached() async throws {
    let file = try await LargeEditorFile(total: 20_000)
    defer { file.stop() }
    try await file.client.goToEditorBoundary("file-1", .end, extending: nil)
    // One page, the one that holds the last line.
    #expect(file.readsFrom == [19_499])
    var landed = try file.landing()
    #expect(landed.range == NSRange(location: landed.text.length, length: 0))
    #expect(file.client.editorNavigationTarget?.position.line == 19_999)

    try await file.client.goToEditorBoundary("file-1", .start, extending: nil)
    #expect(file.readsFrom == [19_499, 0])
    landed = try file.landing()
    #expect(landed.range == NSRange(location: 0, length: 0))
    #expect(file.page.fromLine == 0)
  }

  @MainActor @Test func aSelectionToTheEndKeepsItsStartWhenOnePageHoldsBoth() async throws {
    let file = try await LargeEditorFile(total: 2_400)
    defer { file.stop() }
    try await file.client.goToEditorBoundary("file-1", .end, extending: selection(line: 1_000))
    #expect(file.readsFrom == [400])
    let landed = try file.landing()
    let selected = landed.text.substring(with: landed.range)
    #expect(selected.hasPrefix("line 1000\n") && selected.hasSuffix("line 2399"))
    // The side that moved is the one brought into view.
    let shown = landed.target.revealed(in: landed.range)
    #expect(shown == NSRange(location: landed.text.length, length: 0))
  }

  @MainActor @Test func aSelectionLongerThanAPageStartsAtThePagesEdge() async throws {
    let file = try await LargeEditorFile(total: 20_000)
    defer { file.stop() }
    try await file.client.goToEditorBoundary("file-1", .end, extending: selection(line: 5))
    let landed = try file.landing()
    #expect(landed.range == NSRange(location: 0, length: landed.text.length))
  }

  @MainActor @Test func aSelectionToTheStartEndsWhereItStood() async throws {
    let file = try await LargeEditorFile(total: 20_000)
    defer { file.stop() }
    // The page holds the first line, the window of it in the view does not: no read.
    try await file.client.goToEditorBoundary("file-1", .start, extending: selection(line: 900))
    #expect(file.readsFrom.isEmpty)
    let landed = try file.landing()
    #expect(landed.range.location == 0)
    #expect(landed.text.substring(from: NSMaxRange(landed.range)).hasPrefix("line 900\n"))
    #expect(landed.target.revealed(in: landed.range) == NSRange(location: 0, length: 0))
  }

  @MainActor @Test func theTextViewKeepsTheKeyWhenItHoldsTheEnd() async throws {
    let file = try await LargeEditorFile(total: 30)
    defer { file.stop() }
    #expect(!file.client.reachEditorBoundary(.end, held: file.page, extending: nil))
    #expect(!file.client.reachEditorBoundary(.start, held: file.page, extending: nil))
    #expect(file.client.editorNavigationTarget == nil && file.server.requests.isEmpty)
  }

  /// The view renders a page as soon as it is read: the match is already named by then.
  @MainActor @Test func theLastMatchIsNamedBeforeItsPageIsRead() async throws {
    let file = try await LargeEditorFile(total: 20_000)
    defer { file.stop() }
    let client = file.client
    let seen = file.lineNamedAtTheNextPage()
    try await client.findInEditorFile(
      "file-1", query: EditorFindOptions().query("line"),
      from: TextPosition(line: 0, column: 0), direction: .previous)
    #expect(seen.line == 19_999)
    #expect(try file.landing().range.length == 4)
  }

  @Test func vimGoToFirstAndLastLineNameTheEndOfTheFile() {
    var vim = EditorVimMachine()
    func press(_ key: String) -> EditorVimResult {
      vim.handle(
        .character(key), text: "one\ntwo", viewportStartLine: 0,
        selections: [NSRange(location: 1, length: 0)], language: .plain_text)
    }
    #expect(press("G").boundary == .end)
    #expect(press("g").boundary == nil)
    #expect(press("g").boundary == .start)
    #expect(press("j").boundary == nil)
    // An operator works on the text it holds, as before.
    _ = press("d")
    #expect(press("G").boundary == nil)
  }
#endif
