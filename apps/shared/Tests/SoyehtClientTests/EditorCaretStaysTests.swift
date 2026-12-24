#if os(macOS)
  import Foundation
  import SoyehtProtocol
  import Testing

  @testable import SoyehtClient

  private let lastOfFourteen = numberedLines(14) + "\n"

  @MainActor @Test func theReloadAfterReturnAtTheEndHoldsTheNewLine() async throws {
    let engine = try TextEngine(lastOfFourteen)
    let end = TextPosition(line: 14, column: 0)
    engine.client.enqueueEditorEdits(
      fileId: "file-1",
      edits: [TextEdit(range: SoyehtProtocol.TextRange(start: end, end: end), text: "\n")])
    try await until { engine.isSettled }
    let reloaded = try #require(engine.view?.viewport)
    #expect(reloaded.file.lineCount == 16)
    #expect(reloaded.toLine == 16)
    #expect(
      EditorViewportPaging.localOffset(TextPosition(line: 15, column: 0), in: reloaded) != nil)
    // The view, at line 7 of the file, is not sent to a page that starts there.
    #expect(
      EditorViewportPaging.requestedStart(
        visibleFrom: 6, visibleLines: 12, loadedFrom: reloaded.fromLine, loadedTo: reloaded.toLine,
        totalLines: reloaded.file.lineCount, askedLines: engine.view?.viewportRequestedLines) == nil
    )
  }

  /// The tester's case: Command-Down, Return, AAA, with the view scrolled down to line 7.
  @MainActor @Test(arguments: [14, 15], [true, false])
  func returnAtTheEndThenTypingWritesOnTheNewLine(count: Int, wraps: Bool) async throws {
    for text in [numberedLines(count), numberedLines(count) + "\n"] {
      let surface = try await CaretSurface(text, wraps: wraps)
      surface.scroll(to: 6)
      let last = surface.engine.lines.count - 1
      try surface.click(line: last)
      surface.type("\n")
      try await surface.settle(revision: 2)
      #expect(surface.position == [UInt32(last) + 1, 0])
      surface.type("AAA")
      try await surface.settle(revision: 5)
      #expect(surface.engine.text == text + "\nAAA")
      #expect(surface.position == [UInt32(last) + 1, 3])
    }
  }

  /// The rule: what is typed after an edit goes where that edit put the caret.
  @MainActor @Test(arguments: ["\n", "x"], [true, false])
  func whatIsTypedNextGoesWhereTheLastKeyPutTheCaret(key: String, wraps: Bool) async throws {
    let lines = lastOfFourteen.components(separatedBy: "\n")
    for (line, column) in [
      (0, 0), (0, 3), (0, 6), (6, 0), (6, 3), (6, 6), (13, 0), (13, 7), (14, 0),
    ] {
      let surface = try await CaretSurface(lastOfFourteen, wraps: wraps)
      surface.scroll(to: 6)
      try surface.click(line: line, column: column)
      surface.type(key)
      try await surface.settle(revision: 2)
      surface.type("AAA")
      try await surface.settle(revision: 5)
      var expected = lines
      expected[line] = lines[line].prefix(column) + key + "AAA" + lines[line].dropFirst(column)
      #expect(
        surface.engine.lines == expected.joined(separator: "\n").components(separatedBy: "\n"))
      #expect(surface.text == surface.engine.text)
      let after =
        key == "\n"
        ? [UInt32(line) + 1, 3] : [UInt32(line), UInt32(column) + 4]
      #expect(surface.position == after)
    }
  }

  @MainActor @Test func severalLinesPastedAtTheEndKeepTheCaretAfterThem() async throws {
    let surface = try await CaretSurface(lastOfFourteen)
    try surface.click(line: 14)
    surface.paste("one\ntwo\nthree\n")
    try await surface.settle(revision: 2)
    surface.type("AAA")
    try await surface.settle(revision: 5)
    #expect(surface.engine.text == lastOfFourteen + "one\ntwo\nthree\nAAA")
    #expect(surface.position == [17, 3])
  }

  @MainActor @Test func deletingTheLastLineKeepsTheCaretAtTheNewEnd() async throws {
    let surface = try await CaretSurface(lastOfFourteen)
    try surface.click(line: 14)
    surface.backspace()
    try await surface.settle(revision: 2)
    #expect(surface.position == [13, 7])
    surface.type("AAA")
    try await surface.settle(revision: 5)
    #expect(surface.engine.text == numberedLines(14) + "AAA")
  }

  /// Return on the last line of a full page pushes the caret's line past what a page can hold.
  @MainActor @Test(arguments: [2_000, 5_000], [true, false])
  func aLineAddedPastTheEndOfAFullPageKeepsTheCaret(total: Int, settles: Bool) async throws {
    let surface = try await CaretSurface(numberedLines(total))
    let last = Int(try #require(surface.engine.view?.viewport).toLine) - 1
    try surface.click(line: last)
    surface.type("\n\n")
    if settles { try await surface.settle(revision: 3) }
    surface.type("AAA")
    try await surface.settle(revision: 6)
    #expect(surface.engine.lines.count == total + 2)
    #expect(surface.engine.lines[last...].prefix(3) == ["line \(last + 1)", "", "AAA"])
    #expect(surface.position == [UInt32(last) + 2, 3])
  }

  @MainActor @Test func returnAtTheEndOfALongFileKeepsTheCaret() async throws {
    let surface = try await CaretSurface(numberedLines(5_000))
    surface.scroll(to: 4_980)
    try await surface.settle()
    try surface.click(line: 4_999)
    surface.type("\n")
    try await surface.settle(revision: 2)
    surface.type("AAA")
    try await surface.settle(revision: 5)
    #expect(surface.engine.text == numberedLines(5_000) + "\nAAA")
    #expect(surface.position == [5_000, 3])
  }

  // MARK: The caret is on no page the view has

  @MainActor @Test(arguments: [true, false])
  func aKeyTypedAfterScrollingFarAwayGoesToTheCaret(wraps: Bool) async throws {
    let surface = try await CaretSurface(numberedLines(9_000), wraps: wraps)
    try surface.click(line: 3, column: 4)
    surface.scroll(to: 6_000)
    try await surface.settle()
    #expect(surface.position == [3, 4])
    surface.type("AA\nB")
    // Nothing was typed at the place the text view fell back to.
    #expect(surface.engine.client.editorWriteTasks.isEmpty)
    try await surface.settle(revision: 5)
    var expected = numberedLines(9_000).components(separatedBy: "\n")
    expected.replaceSubrange(3...3, with: ["lineAA", "B 4"])
    #expect(surface.engine.lines == expected)
    #expect(surface.position == [4, 1])
  }

  @MainActor @Test func scrollingBackFindsTheCaretAndAClickElsewhereReplacesIt() async throws {
    let surface = try await CaretSurface(numberedLines(9_000))
    try surface.click(line: 3, column: 4)
    for line: UInt32 in [6_000, 0] {
      surface.scroll(to: line)
      try await surface.settle()
      #expect(surface.position == [3, 4])
      #expect((surface.caret.away == nil) == (line == 0))
    }
    surface.scroll(to: 6_000)
    try await surface.settle()
    try surface.click(line: 6_001, column: 0)
    surface.type("X")
    try await surface.settle(revision: 2)
    #expect(surface.engine.lines[6_001] == "Xline 6002")
  }

  /// The write is answered, and its reload made, after the view has moved to another page.
  @MainActor @Test func anEditAnsweredAfterTheViewScrolledKeepsTheCaret() async throws {
    let surface = try await CaretSurface(numberedLines(9_000))
    try surface.click(line: 3)
    surface.type("\n")
    surface.scroll(to: 6_000)
    try await surface.settle(revision: 2)
    #expect(surface.position == [4, 0])
    surface.type("A")
    try await surface.settle(revision: 3)
    #expect(surface.engine.lines[4] == "A")
  }

  /// The keys that waited were typed for the old place, not for the one just clicked.
  @MainActor @Test func aCaretPutElsewhereDropsTheKeysThatWaited() async throws {
    let keeper = EditorCaretKeeper()
    _ = keeper.selections(
      in: largeFilePage(total: 9_000, from: 5_000), previous: [NSRange(location: 0, length: 0)],
      text: "line 3", from: 3, published: nil)
    var done = 0
    func press() -> Bool { keeper.holds({ done += 1 }, bring: { _ in true }) }
    #expect(press())
    keeper.placed(on: 5_000)
    #expect(!press())
    for _ in 0..<20 { await Task.yield() }
    #expect(done == 0)
  }

  @Test func onlyCommandsThatStartFromTheCaretWaitForIt() {
    for command in ["moveUp:", "deleteBackward:", "insertNewline:", "moveToEndOfLine:"] {
      #expect(EditorCaretKeeper.startsFromCaret(command))
    }
    for command in ["scrollPageDown:", "moveToEndOfDocument:", "cancelOperation:"] {
      #expect(!EditorCaretKeeper.startsFromCaret(command))
    }
  }

  // MARK: The page and the text on screen

  /// Between a key and its reload the client still holds the page without it.
  @MainActor @Test func thePageReadBeforeAKeyIsNotDrawnOverIt() async throws {
    let surface = try await CaretSurface(numberedLines(14))
    try surface.click(line: 13)
    surface.type("\n")
    #expect(surface.caret.isNewer(than: try #require(surface.engine.view).pageRead))
    try await surface.settle(revision: 2)
    #expect(!surface.caret.isNewer(than: try #require(surface.engine.view).pageRead))
  }

  /// The text on screen is the engine's again, though its revision never changed.
  @MainActor @Test func anEditTheEngineRefusedLeavesTheScreen() async throws {
    let surface = try await CaretSurface(numberedLines(14))
    try surface.click(line: 2, column: 0)
    surface.engine.refusesWrites = true
    surface.type("x")
    try await surface.settle()
    #expect(surface.text == numberedLines(14))
    #expect(surface.engine.revision == 1)
  }

  /// The page starts past the end of a file that got shorter: the engine refuses that read.
  @MainActor @Test func aFileCutShortWhileScrolledDeepIsReadFromItsStart() async throws {
    let surface = try await CaretSurface(numberedLines(9_000))
    surface.scroll(to: 6_000)
    try await surface.settle()
    try surface.click(line: 6_001, column: 0)
    try surface.engine.truncate(to: 100)
    try await surface.settle(revision: 2)
    #expect(surface.engine.client.problem == nil)
    #expect(surface.text == numberedLines(100))
    surface.type("A")
    try await surface.settle(revision: 3)
    #expect(surface.engine.text == numberedLines(100) + "A")
  }

  // MARK: The writing panes of the Mac, the iPhone and the iPad

  @MainActor @Test func aWritingPaneKeepsTheCaretOnTheLineReturnAddedAtTheEnd() async throws {
    let engine = try TextEngine(lastOfFourteen)
    var text = WritingViewportText()
    var caret = text.show(try #require(engine.view?.viewport), selection: NSRange())
    caret.location = text.source.utf16.count
    func type(_ keys: String) async throws {
      let made = text.replace(caret, with: keys)
      let change = try #require(made)
      engine.client.enqueueEditorEdits(fileId: "file-1", edits: [change.edit])
      try await until { engine.isSettled }
      caret = text.show(
        try #require(engine.view?.viewport), selection: NSRange(location: change.cursor, length: 0))
    }
    try await type("\n")
    #expect(place(text.position(utf16Offset: caret.location)) == [15, 0])
    try await type("AAA")
    #expect(engine.text == lastOfFourteen + "\nAAA")
  }

  /// A page is full at 2,000 lines: the line added is on none the writing pane reads.
  @Test func aWritingPaneTypesNothingWhereTheCaretOnlyFellBackTo() throws {
    let page = largeFilePage(total: 2_001, from: 0)
    var text = WritingViewportText()
    _ = text.show(page, selection: NSRange())
    let end = text.source.utf16.count
    let made = text.replace(NSRange(location: end, length: 0), with: "\n")
    let added = try #require(made)
    let shown = text.show(page, selection: NSRange(location: added.cursor, length: 0))
    #expect(shown == NSRange(location: end, length: 0))
    #expect(place(text.away) == [2_000, 0])
    text.selected(shown)
    let refused = text.replace(shown, with: "A")
    #expect(refused == nil)
    // The person puts the caret on a line that is there.
    text.selected(NSRange(location: 0, length: 0))
    let typed = text.replace(NSRange(location: 0, length: 0), with: "A")
    #expect(typed != nil)
  }
#endif
