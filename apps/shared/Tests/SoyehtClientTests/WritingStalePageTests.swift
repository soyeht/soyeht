#if os(macOS)
  import Testing

  @testable import SoyehtClient

  // The page the client holds is older than the text of a pane from each key until the reload that
  // key is owed. Drawn in that time, it takes the letter off the screen and the caret before it, so
  // the next key goes to the engine in the wrong place: "abcd" and "e" make "abced".

  /// A font or a theme is changed between two keys: the view is drawn again.
  @MainActor @Test(arguments: WritingSurfaceKind.allCases)
  func aRedrawBetweenTwoKeysKeepsTheFirstInAWritingPane(kind: WritingSurfaceKind) async throws {
    let pane = try WritingSurface("", kind)
    try pane.type("abc")
    try await pane.settle()

    try pane.type("d")
    try pane.draw()
    #expect(pane.source == "abcd")
    #expect(pane.caret == [0, 4])
    try pane.type("e")
    #expect(pane.source == "abcde")

    try await pane.settle()
    #expect(pane.engine.text == "abcde")
    #expect(pane.source == "abcde")
  }

  /// The client has a new page, a key comes before the view is drawn with it.
  @MainActor @Test(arguments: WritingSurfaceKind.allCases)
  func aPageReadBeforeTheLastKeyIsNotDrawnInAWritingPane(kind: WritingSurfaceKind) async throws {
    let pane = try WritingSurface("", kind)
    try pane.type("abc")
    try await until { pane.engine.isSettled }

    try pane.type("d")
    try pane.draw()
    try pane.type("e")
    try await pane.settle()

    #expect(pane.engine.text == "abcde")
    #expect(pane.source == "abcde")
    #expect(pane.caret == [0, 5])
  }

  /// Without a connection the page is given what is typed: it is newer than the key, and drawn.
  @MainActor @Test(arguments: WritingSurfaceKind.allCases)
  func aLineTypedWithoutAConnectionStaysInAWritingPane(kind: WritingSurfaceKind) async throws {
    let pane = try WritingSurface("one", kind)
    pane.engine.client.disconnect()

    try pane.type("\ntwo")
    let typed = pane.source
    try pane.draw()
    #expect(pane.source == typed)
    try pane.type("!")
    try pane.draw()

    #expect(pane.source == typed + "!")
  }

  /// Backspace at the start of the text changes nothing, and is not sent.
  @MainActor @Test func anEditOfAWritingPaneThatChangesNothingIsNotSent() throws {
    let engine = try TextEngine("one")
    var text = WritingViewportText()
    let caret = EditorCaretKeeper()
    let view = try #require(engine.view)
    _ = text.take(view, selection: .init(), caret: caret, in: engine.client)
    let made = engine.client.type("", over: .init(), in: &text, caret: caret, of: "file-1")
    #expect(made == nil)
    #expect(!engine.client.hasUnacknowledgedEdits("file-1"))
  }
#endif
