#if os(macOS)
  import Foundation
  import SoyehtProtocol
  import Testing

  @testable import SoyehtClient

  // A writing pane shows the page the client holds. A reload that asks for the lines the old page
  // had, one for a new document, hides every paragraph typed since: the engine and the file still
  // have them, and the next key lands in the wrong place.

  enum WritingSurfaceKind: CaseIterable { case text, screenplay }

  /// What the text view of a writing pane does with a key and with a page (`WritingTextViewport`,
  /// `ScreenplayViewport` and those of the iPhone), on a plain string.
  @MainActor final class WritingSurface {
    let engine: TextEngine
    private let kind: WritingSurfaceKind
    private var text = WritingViewportText()
    private var selection = NSRange()

    init(_ document: String, _ kind: WritingSurfaceKind, opened: UInt32 = 200) throws {
      engine = try TextEngine(document, opened: opened)
      self.kind = kind
      try draw()
      selection = NSRange(location: text.source.utf16.count, length: 0)
    }

    var source: String { text.source }
    var caret: [UInt32]? { place(text.position(utf16Offset: selection.location)) }

    /// Keys one after the other, none waiting for the answer to the one before.
    func type(_ keys: String) throws {
      for key in keys { try #require(try takes(key)) }
    }

    /// The person selects `range` of the text.
    func select(_ range: NSRange) { selection = range }

    /// Backspace over the selection.
    func erase() throws {
      let change = engine.client.type("", over: selection, in: &text, of: "file-1")
      selection = NSRange(location: try #require(change).cursor, length: 0)
    }

    /// Command-A.
    func selectAll() { selection = NSRange(location: 0, length: text.source.utf16.count) }

    /// Command-C, without a clipboard.
    func copy() { engine.client.didCopy(selection, of: text, in: "file-1") }

    /// Presses a key; false when the pane does not take it.
    func takes(_ key: Character) throws -> Bool {
      guard let cursor = try press(key) else { return false }
      selection = NSRange(location: cursor, length: 0)
      return true
    }

    /// The offset after the key, or nil when the pane did not take it.
    private func press(_ key: Character) throws -> Int? {
      let client = engine.client
      guard kind == .screenplay else {
        return client.type(String(key), over: selection, in: &text, of: "file-1")?.cursor
      }
      let view = try #require(engine.view)
      let edit =
        key == "\n"
        ? view.screenplayAdvance(in: text, cursor: selection.location, kind: .action, tab: false)
        : view.screenplayTyping(in: text, range: selection, replacement: String(key))
      guard let edit, client.type(edit, in: &text, of: "file-1") else { return nil }
      return edit.cursor
    }

    /// Waits until the client has read the page again after the last write, and draws it.
    func settle() async throws {
      try await until { engine.isSettled }
      try draw()
    }

    /// The page the client holds takes the place of the text: another page, font or theme.
    func draw() throws {
      let view = try #require(engine.view)
      let target = engine.client.editorNavigationTarget
      selection = text.take(view, selection: selection, target: target) ?? selection
    }
  }

  @MainActor @Test(arguments: WritingSurfaceKind.allCases)
  func theParagraphsTypedInANewDocumentStayInItsWritingPane(kind: WritingSurfaceKind) async throws {
    let pane = try WritingSurface("", kind)

    try pane.type("field notes from the depot.\nrain on the tin roof all night")
    let typed = pane.source
    try await pane.settle()

    #expect(typed.hasSuffix("\nrain on the tin roof all night"))
    #expect(pane.engine.text == typed)
    #expect(pane.source == typed)
    #expect(pane.caret?.last == 30)
  }

  @MainActor @Test(arguments: WritingSurfaceKind.allCases)
  func theParagraphsTypedAfterAOneLineDocumentStayInItsWritingPane(
    kind: WritingSurfaceKind
  ) async throws {
    let pane = try WritingSurface("a title", kind)

    try pane.type("\nthe first paragraph\nthe second one")
    let typed = pane.source
    try await pane.settle()

    #expect(typed.hasPrefix("a title\n") && typed.hasSuffix("\nthe second one"))
    #expect(pane.engine.text == typed)
    #expect(pane.source == typed)
  }

  @MainActor @Test(arguments: WritingSurfaceKind.allCases)
  func aKeyAfterReturnAndAReloadLandsOnTheNewLineOfAWritingPane(
    kind: WritingSurfaceKind
  ) async throws {
    let pane = try WritingSurface("", kind)
    try pane.type("first line\n")
    let (typed, caret) = (pane.source, pane.caret)
    try await pane.settle()
    #expect(pane.source == typed)
    #expect(pane.caret == caret)

    try pane.type("second")
    try await pane.settle()

    #expect(pane.engine.text == typed + "second")
    #expect(pane.source == typed + "second")
  }

  /// `file.saved` reads the page again too, with nothing typed since.
  @MainActor @Test func aSaveKeepsTheParagraphsOfAWritingPane() async throws {
    let pane = try WritingSurface("", .text)
    try pane.type("one\ntwo\nthree")
    try await pane.settle()
    let reads = pane.engine.reads

    try pane.engine.client.applyEditorEvent(
      .fileSaved,
      .encoded(
        FileSavedEvent(
          eventId: "1", at: "", file: try pane.engine.page(from: 0).file,
          by: FileAuthor(actor: Actor(role: .human_local, client: "test"), name: "you"))))
    try await until { pane.engine.reads > reads }
    try await pane.settle()

    #expect(pane.source == "one\ntwo\nthree")
    #expect(pane.caret == [2, 5])
  }
#endif
