#if os(macOS)
  import Testing

  @testable import SoyehtClient

  // A click in the side list of a writing pane (a slide, a scene) is one jump. Made again by a
  // later drawing, it would take every key typed after it to the start of its line.

  @MainActor @Test(arguments: WritingSurfaceKind.allCases)
  func aJumpFromTheSideListLandsOnceAndTheNextKeysStayWhereThePersonPutsThem(
    kind: WritingSurfaceKind
  ) async throws {
    let pane = try WritingSurface("first\nmiddle\nlast", kind)

    try await pane.engine.client.goToEditorLine("file-1", line: 1)
    try pane.draw()
    #expect(pane.caret == [1, 0])

    try pane.click(line: 2)
    for key in " two" {
      try pane.draw()
      try pane.type(String(key))
    }
    try await pane.settle()

    #expect(pane.engine.text == "first\nmiddle\nlast two")
    #expect(pane.source == "first\nmiddle\nlast two")
    #expect(pane.caret == [2, 8])

    // The same entry of the list, clicked again, is a new jump.
    try await pane.engine.client.goToEditorLine("file-1", line: 1)
    try pane.draw()
    #expect(pane.caret == [1, 0])
  }
#endif
