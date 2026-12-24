#if os(macOS)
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

  private func document(_ file: FileDocument) -> WritingDocument {
    WritingDocument(
      file: file, kind: .screenplay, section: .screenplays, sidecarRevision: "1",
      font: .reading_serif, focusMode: false, fullWidth: false)
  }
#endif
