#if os(macOS)
  import AppKit
  import SoyehtProtocol
  import Testing

  @testable import SoyehtClient

  private func selection(line: UInt32) -> SoyehtProtocol.TextRange {
    let caret = TextPosition(line: line, column: 0)
    return SoyehtProtocol.TextRange(start: caret, end: caret)
  }

  /// A real text view holding the lines of `held`, as the Mac editor's does.
  @MainActor private struct HeldText {
    let view = NSTextView(usingTextLayoutManager: false)
    let held: FileReadResult

    init(_ held: FileReadResult) {
      self.held = held
      view.string = held.lines.map(\.text).joined(separator: "\n")
    }

    func offset(of line: UInt32) throws -> Int {
      try #require(
        EditorViewportPaging.localOffset(TextPosition(line: line, column: 0), in: held))
    }

    /// The selection in the lines and columns of the file.
    func selection() -> SoyehtProtocol.TextRange? {
      let range = view.selectedRange()
      let position = { (offset: Int) in
        EditorEditing.textPosition(
          text: view.string, viewportStartLine: held.fromLine, utf16Offset: offset)
      }
      guard let start = position(range.location), let end = position(NSMaxRange(range)) else {
        return nil
      }
      return SoyehtProtocol.TextRange(start: start, end: end)
    }

    /// A caret on `line`, then three lines selected up or down from it.
    func select(from line: UInt32, upward: Bool) throws {
      view.setSelectedRange(NSRange(location: try offset(of: line), length: 0))
      for _ in 0..<3 {
        if upward {
          view.moveUpAndModifySelection(nil)
        } else {
          view.moveDownAndModifySelection(nil)
        }
      }
    }

    /// The keys, as the Mac's text view passes them on.
    func shift(to boundary: EditorDocumentBoundary, in client: EngineClient) -> Bool {
      boundary.move(
        client, from: held, shift: true,
        {
          if boundary == .end {
            view.moveToEndOfDocumentAndModifySelection(nil)
          } else {
            view.moveToBeginningOfDocumentAndModifySelection(nil)
          }
        }, selection)
    }
  }

  /// On a short file the text view holds everything, and AppKit's own move is the whole move.
  /// To an end it keeps the far edge of the selection, not the line the selection started on:
  /// three lines up from line 10, then to the end, starts at line 7.
  @MainActor @Test func aShiftMoveToAnEndIsTheTextViewsOwnOnAShortFile() async throws {
    let file = try await LargeEditorFile(total: 30)
    defer { file.stop() }
    let text = HeldText(file.page)
    try text.select(from: 10, upward: true)
    #expect(!text.shift(to: .end, in: file.client))
    #expect(text.view.selectedRange().location == (try text.offset(of: 7)))
    #expect(NSMaxRange(text.view.selectedRange()) == text.view.string.utf16.count)

    try text.select(from: 10, upward: false)
    #expect(!text.shift(to: .start, in: file.client))
    #expect(text.view.selectedRange() == NSRange(location: 0, length: try text.offset(of: 13)))
  }

  /// Past the text held the client goes on, from the same end AppKit would have kept.
  @MainActor @Test func aShiftMovePastTheTextHeldKeepsTheSameEnd() async throws {
    let file = try await LargeEditorFile(total: 2_400)
    defer { file.stop() }
    let text = HeldText(largeFilePage(total: 2_400, from: 990, count: 30))
    try text.select(from: 1_000, upward: true)
    #expect(text.shift(to: .end, in: file.client))
    try await until { file.client.editorNavigationTarget?.selectionEnd != nil }
    var landed = try file.landing()
    var selected = landed.text.substring(with: landed.range)
    #expect(selected.hasPrefix("line 997\n") && selected.hasSuffix("line 2399"))

    file.client.acceptEditorRead(largeFilePage(total: 2_400, from: 0))
    file.client.editorNavigationTarget = nil
    try text.select(from: 1_000, upward: false)
    #expect(text.shift(to: .start, in: file.client))
    try await until { file.client.editorNavigationTarget?.selectionEnd != nil }
    landed = try file.landing()
    selected = landed.text.substring(with: landed.range)
    #expect(selected.hasPrefix("line 0\n") && selected.hasSuffix("line 1002\n"))
    #expect(file.client.editorFiles["file-1"]?.selectionNotice == nil)
  }

  /// Whatever the page on screen holds, a selection to an end reads that end's full page, and
  /// the status line says when that is less than the keys asked for.
  @MainActor @Test func aSelectionCutToOnePageSaysHowManyLinesItHolds() async throws {
    let file = try await LargeEditorFile(total: 20_000)
    defer { file.stop() }
    let client = file.client
    var notice: String? { client.editorFiles["file-1"]?.selectionNotice?.text }
    func lines() throws -> Int {
      let landed = try file.landing()
      return landed.text.substring(with: landed.range).split(separator: "\n").count
    }
    let sentence = { (which: String) in
      "Selected the \(which) \(2_000.formatted()) lines. A selection holds one page of the file."
    }

    // A short page that holds the last line, as a plain Cmd+Down leaves it.
    client.acceptEditorRead(largeFilePage(total: 20_000, from: 19_499))
    try await EditorDocumentBoundary.end.reach(
      "file-1", in: client, extending: selection(line: 10))
    #expect(file.readsFrom == [18_000])
    #expect(try lines() == 2_000)
    #expect(notice == sentence("last"))

    try await EditorDocumentBoundary.end.reach(
      "file-1", in: client, extending: selection(line: 19_500))
    #expect(try lines() == 500)
    #expect(notice == nil)

    try await EditorDocumentBoundary.start.reach(
      "file-1", in: client, extending: selection(line: 15_000))
    #expect(try lines() == 2_000)
    #expect(notice == sentence("first"))
  }

  @MainActor @Test func theSentenceStaysWhileItsSelectionDoes() async throws {
    let file = try await LargeEditorFile(total: 20_000)
    defer { file.stop() }
    let client = file.client
    try await EditorDocumentBoundary.end.reach(
      "file-1", in: client, extending: selection(line: 10))
    let whole = SoyehtProtocol.TextRange(
      start: TextPosition(line: 18_000, column: 0), end: TextPosition(line: 19_999, column: 10))
    let follow = { (now: SoyehtProtocol.TextRange) in
      EditorSelectionNotice.follow(in: client, "file-1") { now }
      return client.editorFiles["file-1"]?.selectionNotice != nil
    }
    // What the view reports before it has applied the selection does not end it.
    #expect(follow(selection(line: 19_999)))
    #expect(follow(whole))
    #expect(follow(whole))
    #expect(!follow(selection(line: 18_000)))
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
    try await EditorDocumentBoundary.end.reach("file-1", in: file.client, extending: nil)
    // One page, the one that holds the last line.
    #expect(file.readsFrom == [19_499])
    var landed = try file.landing()
    #expect(landed.range == NSRange(location: landed.text.length, length: 0))
    #expect(file.client.editorNavigationTarget?.position.line == 19_999)

    try await EditorDocumentBoundary.start.reach("file-1", in: file.client, extending: nil)
    #expect(file.readsFrom == [19_499, 0])
    landed = try file.landing()
    #expect(landed.range == NSRange(location: 0, length: 0))
    #expect(file.page.fromLine == 0)
  }

  @MainActor @Test func aSelectionToTheEndKeepsItsStartWhenOnePageHoldsBoth() async throws {
    let file = try await LargeEditorFile(total: 2_400)
    defer { file.stop() }
    try await EditorDocumentBoundary.end.reach(
      "file-1", in: file.client, extending: selection(line: 1_000))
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
    try await EditorDocumentBoundary.end.reach(
      "file-1", in: file.client, extending: selection(line: 5))
    let landed = try file.landing()
    #expect(landed.range == NSRange(location: 0, length: landed.text.length))
    #expect(file.readsFrom == [18_000])
  }

  @MainActor @Test func aSelectionToTheStartEndsWhereItStood() async throws {
    let file = try await LargeEditorFile(total: 20_000)
    defer { file.stop() }
    // The page holds the first line, the window of it in the view does not: no read.
    try await EditorDocumentBoundary.start.reach(
      "file-1", in: file.client, extending: selection(line: 900))
    #expect(file.readsFrom.isEmpty)
    let landed = try file.landing()
    #expect(landed.range.location == 0)
    #expect(landed.text.substring(from: NSMaxRange(landed.range)).hasPrefix("line 900\n"))
    #expect(landed.target.revealed(in: landed.range) == NSRange(location: 0, length: 0))
  }

  @MainActor @Test func theTextViewKeepsTheKeyWhenItHoldsTheEnd() async throws {
    let file = try await LargeEditorFile(total: 30)
    defer { file.stop() }
    var moves = 0
    for boundary in [EditorDocumentBoundary.end, .start] {
      let further = boundary.move(
        file.client, from: file.page, shift: false, { moves += 1 }, { nil })
      #expect(!further)
    }
    #expect(moves == 2)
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
    let last = press("G")
    #expect(last.boundary == .end)
    // The end of the last line, where the jump past the text held lands too.
    #expect(last.selections == [NSRange(location: 7, length: 0)])
    #expect(press("g").boundary == nil)
    #expect(press("g").boundary == .start)
    #expect(press("j").boundary == nil)
    // An operator works on the text it holds, as before.
    _ = press("d")
    #expect(press("G").boundary == nil)
  }
#endif
