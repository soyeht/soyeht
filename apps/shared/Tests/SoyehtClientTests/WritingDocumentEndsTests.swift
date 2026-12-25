#if os(macOS)
  import Foundation
  import SoyehtProtocol
  import Testing

  @testable import SoyehtClient

  // A writing pane holds one page of 2,000 lines. "The end" and "all" mean the document.

  private func numbered(_ count: Int) -> String {
    (0..<count).map { "line \($0)" }.joined(separator: "\n")
  }

  /// A document with more lines than a page, which each name themselves.
  @MainActor private func longPane(_ kind: WritingSurfaceKind = .text) throws -> WritingSurface {
    let pane = try WritingSurface(numbered(3_000), kind, opened: 2_000)
    #expect(pane.source == numbered(2_000))
    return pane
  }

  @MainActor @Test(arguments: WritingSurfaceKind.allCases)
  func goingToTheEndGoesToTheEndOfTheDocument(kind: WritingSurfaceKind) async throws {
    let pane = try longPane(kind)
    let client = pane.engine.client
    let end = try #require(WritingEndCommand(selector: "moveToEndOfDocument:"))
    #expect(client.does(end, in: "file-1"))
    try await until { client.editorFiles["file-1"]?.viewport?.toLine == 3_000 }
    try pane.draw()
    #expect(pane.caret == [2_999, 9])

    try pane.type(" END")
    try await pane.settle()
    #expect(pane.engine.text == numbered(3_000) + " END")
    #expect(pane.source.hasSuffix("line 2999 END"))
    // The text view does it now, and the start is on another page.
    #expect(!client.does(end, in: "file-1"))
    let start = try #require(WritingEndCommand(selector: "moveToBeginningOfDocument:"))
    #expect(client.does(start, in: "file-1"))
    try await until { client.editorFiles["file-1"]?.viewport?.fromLine == 0 }
    try pane.draw()
    #expect(pane.caret == [0, 0])
  }

  /// Go to Line for a line of the page: no page comes that the caret could land on. It lands at
  /// once, in the text typed since, and no later page takes it back there.
  @MainActor @Test(arguments: WritingSurfaceKind.allCases)
  func goingToALineOfThePageLandsAtOnceAndOnlyOnce(kind: WritingSurfaceKind) async throws {
    let pane = try longPane(kind)
    let client = pane.engine.client
    try pane.click(line: 5)
    try pane.type("\n")
    try await client.goToEditorLine("file-1", line: 11)
    let read = pane.engine.view?.pageRead
    try pane.draw()
    #expect(pane.caret == [11, 0])
    #expect(pane.engine.view?.pageRead == read)

    try pane.type("x")
    try pane.click(line: 20)
    try pane.type("y")
    try await pane.settle()
    #expect(pane.engine.view?.pageRead != read)
    #expect(pane.caret == [20, 8])
    // Return in a screenplay leaves an empty line too.
    let added = kind == .screenplay ? 2 : 1
    let lines = pane.engine.text.components(separatedBy: "\n")
    #expect(lines[11] == "xline \(11 - added)")
    #expect(lines[20] == "line \(20 - added)y")
  }

  @MainActor @Test func goingToTheEndWithoutAConnectionIsTold() async throws {
    let pane = try longPane()
    let client = pane.engine.client
    client.disconnect()
    #expect(client.does(WritingEndCommand(.end, extendsSelection: false), in: "file-1"))
    try await until { client.problem != nil }
    try pane.draw()
    #expect(pane.caret == [1_999, 9])
  }

  @MainActor @Test(arguments: WritingSurfaceKind.allCases)
  func deletingAllOfADocumentThatIsNotAllLoadedChangesNothing(
    kind: WritingSurfaceKind
  ) async throws {
    let pane = try longPane(kind)
    pane.selectAll()
    #expect(try !pane.takes("x"))
    #expect(
      pane.engine.client.problem
        == "Nothing was changed: only lines 1 to 2,000 of 3,000 are loaded, not the whole text.")
    #expect(!pane.engine.client.hasUnacknowledgedEdits("file-1"))
    #expect(pane.source == numbered(2_000))

    let whole = try WritingSurface("one\ntwo", kind)
    whole.selectAll()
    try whole.type("x")
    try await whole.settle()
    #expect(whole.engine.text == "x")
  }

  @MainActor @Test func formattingAllOfADocumentThatIsNotAllLoadedChangesNothing() async throws {
    let pane = try longPane()
    let client = pane.engine.client
    var formats = 0
    let answer = try #require(client.requestStub)
    let file = try #require(client.editorFiles["file-1"]?.file)
    client.requestStub = { method, params in
      guard method == .writingFormat else { return try await answer(method, params) }
      formats += 1
      return try .encoded(WritingFormatResult(file: file))
    }
    client.writingDocuments["file-1"] = WritingDocumentView(document: document(file))
    func bold(to end: TextPosition) async -> String? {
      let range = TextRange(start: TextPosition(line: 0, column: 0), end: end)
      do {
        _ = try await client.formatWritingDocument(fileId: "file-1", range: range, kind: .bold)
        return nil
      } catch { return error.localizedDescription }
    }

    let refused = await bold(to: TextPosition(line: 1_999, column: 9))
    #expect(
      refused
        == "Nothing was changed: only lines 1 to 2,000 of 3,000 are loaded, not the whole text. "
        + "Select fewer lines to format them.")
    #expect(formats == 0)
    // A selection that stops before the end of the page is one the person made.
    _ = await bold(to: TextPosition(line: 1_999, column: 0))
    #expect(formats == 1)
    // The pane is used to the end: its engine answers whether it is there before each format.
    #expect(pane.engine.text == numbered(3_000))
  }

  /// A document past its limits is a long one, so which lines are loaded is said as well.
  @MainActor @Test func theLineUnderAPageSaysItsLinesAndThatTheLimitWasPassed() throws {
    let view = try #require(try longPane(.screenplay).engine.view)
    var writing = opened(view.file)
    #expect(
      WritingDisplayText.footnote(view.viewport, of: writing) == "Lines 1 to 2,000 of 3,000")
    writing.isPastLimits = true
    #expect(
      WritingDisplayText.footnote(view.viewport, of: writing)
        == "Lines 1 to 2,000 of 3,000. "
        + WritingDisplayText.pastLimits(.screenplay, isOpen: true))
  }

  @MainActor @Test func copyingAllOfThePageSaysWhichLinesItWas() throws {
    let pane = try longPane()
    // The caret alone, then all of the page.
    pane.copy()
    #expect(pane.engine.client.problem == nil)
    pane.selectAll()
    pane.copy()
    #expect(pane.engine.client.problem == "Copied lines 1 to 2,000 of 3,000.")

    let whole = try WritingSurface("one\ntwo", .text)
    whole.selectAll()
    whole.copy()
    #expect(whole.engine.client.problem == nil)
  }

  @MainActor @Test func aSelectionDoesNotStopShortOfTheEndInSilence() throws {
    let client = try longPane().engine.client
    let command = try #require(
      WritingEndCommand(selector: "moveToEndOfDocumentAndModifySelection:"))
    #expect(client.does(command, in: "file-1"))
    #expect(
      client.problem == "The selection stays as it was: only lines 1 to 2,000 of 3,000 are loaded.")
    #expect(client.editorNavigationTarget == nil)
    #expect(!client.does(WritingEndCommand(.start, extendsSelection: true), in: "file-1"))
    #expect(WritingEndCommand(selector: "moveDown:") == nil)
  }

  @MainActor @Test func aPaneSaysWhichPartOfItsDocumentItHas() throws {
    let long = try longPane().engine.view?.viewport
    #expect(WritingDisplayText.part(long) == "Lines 1 to 2,000 of 3,000")
    let whole = try WritingSurface("one\ntwo", .text).engine.view?.viewport
    #expect(WritingDisplayText.part(whole) == nil)
    #expect(WritingDisplayText.part(nil) == nil)
  }

  /// The pane is chosen again, or its connection is new.
  @MainActor @Test func aPaneThatIsLoadedAgainStaysOnItsPage() async throws {
    let engine = try TextEngine(numbered(3_000), opened: 2_000)
    let client = engine.client
    let file = try #require(engine.view?.file)
    client.writingDocuments["file-1"] = WritingDocumentView(document: document(file))
    try await client.goToEditorLine("file-1", line: 2_999)
    let page = engine.view?.viewport?.fromLine
    #expect(page != 0)
    // The engine of these tests has no structure to give.
    await #expect(throws: ClientFailure.self) { try await client.loadWritingPane("pane-1") }
    #expect(engine.view?.viewport?.fromLine == page)
  }

  /// No structure comes, so the pane that is drawn from it has to say why.
  @MainActor @Test func aScreenplayPastTheLimitsOfItsStructureIsMarked() async throws {
    let engine = try TextEngine("INT. ROOM")
    let client = engine.client
    let file = try #require(engine.view?.file)
    client.writingDocuments["file-1"] = WritingDocumentView(document: document(file))
    client.requestStub = { method, _ in
      guard method == .fileRead else {
        throw ClientFailure.remote(ErrorKind.writing_limit_exceeded.rawValue, "too many")
      }
      return try .encoded(engine.page(from: 0))
    }
    await #expect(throws: ClientFailure.self) { try await client.loadWritingPane("pane-1") }
    #expect(client.writingDocuments["file-1"]?.isPastLimits == true)
    #expect(client.writingDocuments["file-1"]?.structure == nil)
    #expect(
      WritingDisplayText.pastLimits(.screenplay)
        == "This screenplay is too long to show. It can have 10,000 elements and 1,000 scenes.")
  }

  /// The document got shorter than where the pane's page starts: the last page is read.
  @MainActor @Test func aChangeOfADocumentThatGotShorterShowsItsLastPage() async throws {
    let engine = try TextEngine(numbered(6_000), opened: 2_000)
    let client = engine.client
    try await client.goToEditorLine("file-1", line: 5_999)
    #expect(try #require(engine.view?.viewport).fromLine > 2_500)
    let answer = try #require(client.requestStub)
    client.requestStub = { method, params in
      guard method == .writingFormat else { return try await answer(method, params) }
      try engine.truncate(to: 2_500)
      return try .encoded(WritingFormatResult(file: engine.page(from: 0).file))
    }
    let file = try #require(engine.view?.file)
    client.writingDocuments["file-1"] = WritingDocumentView(document: document(file))
    let place = TextPosition(line: 5_999, column: 0)

    _ = try await client.formatWritingDocument(
      fileId: "file-1", range: TextRange(start: place, end: place), kind: .bold)
    #expect(engine.view?.viewport?.toLine == 2_500)
    #expect(engine.view?.viewport?.fromLine == 500)
  }

  /// The document passes a limit while it is open: the structure it had stays, and the pane says
  /// that it will not open again.
  @MainActor @Test func aDocumentThatPassesALimitWhileItIsOpenSaysSo() async throws {
    let engine = try TextEngine("INT. ROOM")
    let client = engine.client
    let file = try #require(engine.view?.file)
    client.writingDocuments["file-1"] = opened(file)
    let answer = try #require(client.requestStub)
    client.requestStub = { method, params in
      guard method == .writingStructure else { return try await answer(method, params) }
      throw ClientFailure.remote(ErrorKind.writing_limit_exceeded.rawValue, "too many")
    }
    client.enqueueEditorEdits(
      fileId: "file-1",
      edits: [
        TextEdit(
          range: TextRange(
            start: TextPosition(line: 0, column: 9), end: TextPosition(line: 0, column: 9)),
          text: "S")
      ])

    try await until { client.writingDocuments["file-1"]?.isPastLimits == true }
    let writing = client.writingDocuments["file-1"]
    #expect(writing?.structure != nil)
    #expect(client.problem == nil)
    #expect(
      WritingDisplayText.footnote(engine.view?.viewport, of: writing)
        == "This screenplay is too long to open again. "
        + "It can have 10,000 elements and 1,000 scenes.")
  }

  /// A screenplay whose structure was read.
  private func opened(_ file: FileDocument) -> WritingDocumentView {
    let open = document(file)
    return WritingDocumentView(
      document: open,
      structure: WritingStructureResult(
        document: open, slides: [], scenes: [], elements: [], variants: [], beats: [],
        wordCount: 2, truncated: false))
  }

  private func document(_ file: FileDocument) -> WritingDocument {
    WritingDocument(
      file: file, kind: .screenplay, section: .screenplays, sidecarRevision: "1",
      font: .reading_serif, focusMode: false, fullWidth: false)
  }
#endif
