#if os(macOS)
  import AppKit
  import Testing

  @testable import SoyehtClient

  private let escape: UInt16 = 53

  /// The find bar of an editor and a sheet, which have the keyboard a moment after they are asked for,
  /// and a pane that is still there a moment after it was closed.
  /// In the suite of the overlays: they run one at a time.
  extension OverlayKeyboardTests {
    /// Whatever changes a document starts with a key its text gets.
    @Test(arguments: [0, 4])
    func whatIsTypedRightAfterFindGoesIntoItsField(selected: Int) async throws {
      let desk = try await Desk()
      defer { desk.close() }
      let text = try #require(desk.editor("a"))
      desk.window.makeFirstResponder(text)
      text.setSelectedRange(NSRange(location: 0, length: selected))
      text.openFind(desk.findBar, replace: false, selection: nil)
      #expect(desk.window.firstResponder === desk.keyboard, "in the same turn, before its field")
      for key in ["4", "2"] { try desk.press(key) }
      #expect(await desk.until { desk.findBar.query.hasSuffix("42") })
      #expect(desk.field("Find").map(desk.has) == true)
      #expect(text.string == "file a" && text.keys == 0)
      #expect(text.selectedRange() == NSRange(location: 0, length: selected))

      // The field is there: a second request finds it, and nothing is watched after it.
      desk.window.makeFirstResponder(text)
      await desk.turn()
      text.openFind(desk.findBar, replace: false, selection: nil)
      try desk.press("7")
      #expect(await desk.until { desk.findBar.query.contains("7") })
      #expect(text.string == "file a" && text.keys == 0)
    }

    /// The field may never come, or the person goes elsewhere before it does.
    @Test func theKeysThatWaitForAFieldGoNowhereElse() async throws {
      let desk = try await Desk()
      defer { desk.close() }
      let (text, other) = (try #require(desk.editor("a")), try #require(desk.editor("b")))
      let keyboard = try #require(desk.keyboard)
      desk.window.makeFirstResponder(text)
      keyboard.fieldComing()
      try desk.press("4")
      try desk.press("\u{1B}", code: escape)
      #expect(desk.has(text) && text.keys == 1, "Escape is the text's again")

      keyboard.fieldComing()
      try desk.press("4")
      desk.window.makeFirstResponder(other)
      await desk.turn()
      try desk.press("X")
      #expect(text.string == "file a" && other.string.contains("X") && !other.string.contains("4"))

      // The palette comes instead, and gives the keyboard back to the text and not to what waited.
      desk.window.makeFirstResponder(text)
      keyboard.fieldComing()
      try desk.press("4")
      await desk.openPalette(over: "a")
      await desk.turn()
      #expect(desk.model.query.isEmpty)
      desk.menu.close(.editorPalette)
      #expect(desk.has(text))
    }

    /// A close asks in a sheet, which the system attaches after the window's next update.
    @Test func noKeyReachesAPaneOnceASheetIsAskedFor() async throws {
      let desk = try await Desk()
      defer { desk.close() }
      let text = try #require(desk.editor("a"))
      desk.window.makeFirstResponder(text)
      desk.select("a")
      desk.menu.asks(for: \.closingPane)
      for key in ["4", "\r"] { NSApp.sendEvent(try keyPress(key, code: 0, in: desk.window)) }
      #expect(text.keys == 0 && desk.has(text), "the keyboard stays, for when it is answered")
      desk.select("a")
      try desk.press("X")
      #expect(text.keys == 1 && text.string.contains("X"))
    }

    /// A file with nothing to ask closes at once for the person, and later for the engine.
    @Test func noKeyReachesAPaneThatIsClosing() async throws {
      let desk = try await Desk()
      defer { desk.close() }
      let (text, other) = (try #require(desk.editor("a")), try #require(desk.editor("b")))
      desk.select("a")
      desk.window.makeFirstResponder(text)
      desk.menu.paneCloses("a")
      for key in ["4", "2"] { try desk.press(key) }
      #expect(text.string == "file a" && text.keys == 0 && other.keys == 0)
      desk.menu.paneStays("a")
      try desk.press("X")
      #expect(text.string.contains("X") && text.keys == 1, "the engine refused")
      desk.menu.paneCloses("a")
      desk.select("b")
      desk.menu.paneStays("a")
      #expect(desk.window.firstResponder === desk.window, "a tab nobody sees gets no key")
      desk.select("a")
      desk.window.makeFirstResponder(text)

      desk.menu.paneCloses("a")
      desk.model.editors = ["b"]
      #expect(await desk.until { desk.editor("a") == nil })
      try desk.press("4")
      #expect(text.keys == 1 && other.keys == 0)
      #expect(desk.window.firstResponder === desk.window, "nobody has it, and no view holds it")
      desk.window.makeFirstResponder(other)
      try desk.press("X")
      #expect(other.string.contains("X"))
    }
  }
#endif
