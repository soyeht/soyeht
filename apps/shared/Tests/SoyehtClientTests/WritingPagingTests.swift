#if os(macOS)
  import Foundation
  import SoyehtProtocol
  import Testing

  @testable import SoyehtClient

  // A writing pane that is scrolled reads the next page, as the code pane does, and a key pressed
  // after that goes to the caret and not to the place on screen.

  /// A document of 6,000 lines with the caret after "line 11", scrolled two pages away.
  @MainActor private func scrolledAway(_ kind: WritingSurfaceKind) async throws -> WritingSurface {
    let pane = try WritingSurface(numberedLines(6_000), kind, opened: 2_000)
    try pane.click(line: 10)
    try pane.scroll(to: 4_500)
    try await pane.settle()
    #expect(pane.source.hasPrefix("line 4001\n"))
    #expect(pane.caretIsAway && pane.caret == [10, 7])
    return pane
  }

  @MainActor @Test(arguments: WritingSurfaceKind.allCases)
  func keysTypedAfterScrollingAwayGoToTheCaret(kind: WritingSurfaceKind) async throws {
    let pane = try await scrolledAway(kind)
    pane.press("abc")
    #expect(!pane.engine.client.hasUnacknowledgedEdits("file-1"))
    try await pane.drawing { $0.source.contains("line 11abc\n") }
    #expect(!pane.caretIsAway && pane.caret == [10, 10])
    try await pane.settle()
    #expect(
      pane.engine.text
        == numberedLines(6_000).replacing("line 11\n", with: "line 11abc\n", maxReplacements: 1))
    #expect(pane.engine.client.problem == nil)
  }

  @MainActor @Test(arguments: WritingSurfaceKind.allCases)
  func keysWaitForACaretPageThatIsSlow(kind: WritingSurfaceKind) async throws {
    let pane = try await scrolledAway(kind)
    let read = HeldRead()
    pane.engine.beforeRead = { _ in try await read.hold() }
    pane.press("ab")
    try await until { read.isAsked }
    pane.backspace()
    pane.press("c")
    try pane.draw()
    #expect(pane.source.hasPrefix("line 4001\n"), "the page on screen has none of them")
    pane.engine.beforeRead = nil
    read.resume()
    try await pane.drawing { $0.source.contains("line 11ac\n") }
    try await pane.settle()
    #expect(pane.engine.text.contains("line 11ac\nline 12\n"))
    #expect(pane.engine.client.problem == nil)
  }

  @MainActor @Test func keysWhosePageDoesNotComeAreToldOnce() async throws {
    let pane = try await scrolledAway(.text)
    pane.engine.beforeRead = { _ in throw ClientFailure.remote("internal_error", "no") }
    pane.press("abc")
    try await until { pane.engine.client.problem != nil }
    #expect(pane.engine.client.problem == ClientPolicy.editorKeysNotTyped)
    try pane.draw()
    #expect(!pane.engine.client.hasUnacknowledgedEdits("file-1"))
    #expect(pane.engine.text == numberedLines(6_000))
    #expect(pane.caret == [10, 7])
  }

  /// A pane that shows the page of the caret asks for it by itself. When that page does not come no
  /// key was lost, so nothing is said, and the next key still finds the caret.
  @MainActor @Test(arguments: WritingSurfaceKind.allCases)
  func aPageWithoutTheCaretRaisesNoNotice(kind: WritingSurfaceKind) async throws {
    let pane = try WritingSurface(numberedLines(6_000), kind, opened: 2_000)
    let client = pane.engine.client
    try pane.click(line: 10)
    try await client.loadEditorViewport(fileId: "file-1", fromLine: 4_500)
    let reads = pane.engine.reads
    pane.engine.beforeRead = { _ in throw ClientFailure.remote("internal_error", "no") }
    try pane.draw()
    #expect(pane.caretIsAway)
    try await until { pane.engine.reads > reads }
    for _ in 0..<200 { await Task.yield() }
    #expect(client.problem == nil)

    pane.engine.beforeRead = nil
    pane.press("x")
    try await pane.drawing { $0.source.contains("line 11x\n") }
    #expect(client.problem == nil)
  }

  /// A writing pane has no status bar to say it in, so each key that is not taken is answered.
  @MainActor @Test func aKeyForACaretThatIsAwayIsToldWithoutAConnection() async throws {
    let pane = try await scrolledAway(.text)
    let client = pane.engine.client
    client.disconnect()
    for _ in 0..<2 {
      client.problem = nil
      pane.press("a")
      #expect(client.problem == ClientPolicy.editorNotConnectedCaretAway)
    }
    #expect(!client.hasUnacknowledgedEdits("file-1"))
  }

  /// The person clicked in the page they scrolled to: the next key belongs there.
  @MainActor @Test func aClickInThePageOnScreenPutsTheCaretThere() async throws {
    let pane = try await scrolledAway(.text)
    try pane.click(line: 4_510)
    pane.press("x")
    try await pane.settle()
    #expect(pane.engine.text.contains("line 4511x\nline 4512\n"))
    #expect(pane.engine.text.contains("line 11\nline 12\n"))
  }

  /// A scene of the list, on another page and then on the one on screen, in a pane that pages as
  /// it is scrolled and in one that shows the page of the caret.
  @MainActor @Test(arguments: [true, false])
  func aJumpToALineTakesTheCaretThere(isScrolled: Bool) async throws {
    let pane =
      isScrolled
      ? try await scrolledAway(.text)
      : try WritingSurface(numberedLines(6_000), .text, opened: 2_000)
    for line: UInt32 in [2_500, 2_510] {
      try await pane.engine.client.goToEditorLine("file-1", line: line)
      try await pane.settle()
      #expect(!pane.caretIsAway && pane.caret == [line, 0])
    }
    pane.press("x")
    try await pane.settle()
    #expect(pane.caret == [2_510, 1])
    #expect(pane.engine.text.contains("line 2510\nxline 2511\n"))
  }

  /// The page is full, and Return pushes the caret's line past its end.
  @MainActor @Test(arguments: WritingSurfaceKind.allCases)
  func typingPastTheEndOfAFullPageGoesOn(kind: WritingSurfaceKind) async throws {
    let pane = try WritingSurface(numberedLines(2_000), kind, opened: 2_000)
    try pane.click(line: 1_999)
    try pane.scroll(to: 1_985)
    pane.press("\n")
    try await pane.settle()
    pane.press("on and on")
    try await pane.settle()
    try await pane.drawing { $0.engine.isSettled && $0.engine.text.hasSuffix("on and on") }
    #expect(pane.source.hasSuffix("on and on"))
  }
#endif
