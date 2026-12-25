#if os(macOS)
  import AppKit
  import SwiftTerm
  import Testing

  @testable import SoyehtClient

  /// A button of the rail, as the system's keyboard navigation gives it the keyboard.
  private final class RailButton: NSView {
    override var acceptsFirstResponder: Bool { true }
  }

  private let escape: UInt16 = 53
  private let enter: UInt16 = 36

  /// The editor's palette. In the suite of the other overlays: they run one at a time.
  extension OverlayKeyboardTests {
    /// A line and a symbol are places in the file that is open, and move its caret under the palette.
    @Test(arguments: [("a line", 0), ("a symbol", 5)])
    func aPlaceChosenInThePaletteHasTheKeyboardAtItsCaret(what: String, place: Int) async throws {
      let desk = try await Desk()
      defer { desk.close() }
      let text = try await desk.openPaletteOverText("a")
      text.setSelectedRange(NSRange(location: place, length: 0))
      desk.choose("a")
      #expect(await desk.leaves(.editorPalette))
      try desk.press("X")
      var expected = "file a"
      expected.insert("X", at: expected.index(expected.startIndex, offsetBy: place))
      #expect(text.string == expected, "\(what)")
    }

    @Test func escapeInThePaletteGivesTheEditorItsKeyboardBack() async throws {
      let desk = try await Desk()
      defer { desk.close() }
      let text = try desk.edit("a", caret: 4)
      await desk.openPalette(over: "a")
      try desk.press("\u{1B}", code: escape)
      #expect(desk.menu.overlay == nil)
      #expect(await desk.leaves(.editorPalette))
      try desk.press("X")
      #expect(text.string == "fileX a")
    }

    @Test func escapeInThePaletteGivesAComposerItsKeyboardBack() async throws {
      let desk = try await Desk()
      defer { desk.close() }
      let composer = try desk.editComposer(caret: 2)
      await desk.openPalette(over: "a")
      for key in ["d", "e"] { try desk.press(key) }
      try desk.press("\u{1B}", code: escape)
      #expect(await desk.leaves(.editorPalette))
      #expect(desk.has(composer))
      try desk.press("X")
      #expect(desk.model.composer == "drXaft", "the caret is where it was")
    }

    /// The file is a tab that is drawn already, or comes after the palette is gone.
    @Test(arguments: ["b", "new"])
    func aFileOpenedFromThePaletteHasTheKeyboard(paneId: String) async throws {
      let desk = try await Desk()
      defer { desk.close() }
      desk.window.makeFirstResponder(desk.terminal)
      await desk.openPalette(over: "pane-a")
      desk.choose(paneId)
      #expect(await desk.leaves(.editorPalette))
      if paneId == "new" {
        #expect(desk.window.firstResponder === desk.window)
        desk.model.editors.append(paneId)
      }
      #expect(await desk.until { desk.editor(paneId).map(desk.has) == true })
      try desk.press("X")
      #expect(desk.editor(paneId)?.string.contains("X") == true)
    }

    @Test func aButtonOfTheRailDoesNotKeepTheKeyboardOfAChosenPlace() async throws {
      let desk = try await Desk()
      defer { desk.close() }
      let rail = RailButton()
      desk.window.contentView?.addSubview(rail)
      try await desk.openPaletteOverText("a")
      desk.choose("a")
      desk.window.makeFirstResponder(rail)
      #expect(await desk.leaves(.editorPalette))
      #expect(desk.editor("a").map(desk.has) == true, "it got it as the palette's field went")

      desk.window.makeFirstResponder(rail)
      await desk.openPalette(over: "a")
      try desk.press("\u{1B}", code: escape)
      #expect(await desk.leaves(.editorPalette))
      #expect(desk.window.firstResponder === rail, "Escape changes nothing")
      await desk.openPalette(over: "a")
      desk.choose("a")
      #expect(desk.editor("a").map(desk.has) == true, "it had it before the palette")

      await desk.openPalette(over: "a")
      desk.choose("new")
      desk.window.makeFirstResponder(rail)
      desk.model.editors.append("new")
      #expect(await desk.until { desk.editor("new").map(desk.has) == true }, "drawn later")
    }

    /// Return and Command-P back to back: the window has not drawn in between, so the palette's field
    /// never left and does not ask for the keyboard again.
    @Test func aPaletteOpenedAgainBeforeTheWindowDrawsHasTheKeysInItsField() async throws {
      let desk = try await Desk()
      defer { desk.close() }
      let text = try await desk.openPaletteOverText("a")
      desk.choose("a")
      #expect(desk.has(text))
      desk.menu.open(.editorPalette)
      for key in ["4", "2"] { try desk.press(key) }
      #expect(await desk.until { desk.model.query == "42" })
      #expect(text.keys == 0)
      try desk.press("\u{1B}", code: escape)
      #expect(await desk.leaves(.editorPalette))
      #expect(desk.has(text))
    }

    /// The caret is in the text when the command comes, and the next keys are there before the field is.
    /// Whatever changes a document starts with a key its text gets.
    @Test func whatIsTypedRightAfterTheCommandNeverReachesTheDocument() async throws {
      let desk = try await Desk()
      defer { desk.close() }
      let text = try desk.edit("a", caret: 6)
      try desk.press("X")
      let (document, keys) = (text.string, text.keys)
      #expect(document == "file aX" && keys == 1, "the caret is in it")
      NotificationCenter.default.post(name: Desk.showPalette, object: nil)
      #expect(desk.window.firstResponder === desk.keyboard, "in the same turn, before its field")
      for key in ["4", "2"] { try desk.press(key) }
      #expect(await desk.until { desk.model.query == "42" })
      #expect(text.string == document && text.keys == keys)
    }

    /// A large file holds the main thread as it is drawn, and the palette's field waits with it.
    @Test func whatIsTypedBeforeThePalettesFieldIsDrawnGoesIntoIt() async throws {
      let desk = try await Desk()
      defer { desk.close() }
      desk.menu.open(.editorPalette)
      for key in ["4", "2"] { try desk.press(key) }
      try desk.press("\r", code: enter)
      #expect(desk.window.firstResponder === desk.keyboard && desk.model.query.isEmpty)
      desk.model.editors.append("new")
      #expect(await desk.until { desk.model.submitted == "42" }, "in order, and Return after them")
      #expect(desk.model.returns == 0 && desk.editor("new")?.string == "file new")

      // Keys that no field came for are gone with the overlay.
      desk.menu.close(.editorPalette)
      #expect(await desk.leaves(.editorPalette))
      desk.model.query = ""
      desk.menu.open(.editorPalette)
      try desk.press("9")
      desk.menu.close(.editorPalette)
      #expect(await desk.leaves(.editorPalette))
      await desk.open(.needsYou)
      #expect(await desk.until { desk.field("Search").map(desk.has) == true })
      await desk.turn()
      #expect(desk.model.query.isEmpty)
    }

    /// A text may refuse to give up the keyboard, as one does with an edit it cannot end.
    @Test func whatWaitsForThePaletteIsNotForAPaneThatKeepsTheKeyboard() async throws {
      let desk = try await Desk()
      defer { desk.close() }
      let text = try #require(desk.editor("a"))
      desk.menu.open(.editorPalette)
      try desk.press("4")
      text.keepsKeyboard = true
      desk.window.makeFirstResponder(text)
      await desk.turn()
      try desk.press("2")
      #expect(desk.has(text) && text.keys == 0 && text.string == "file a")
      text.keepsKeyboard = false
    }

    @Test func aFileDrawnUnderThePaletteLeavesTheKeyboardInItsField() async throws {
      let desk = try await Desk()
      defer { desk.close() }
      try await desk.openPaletteOverText("a")
      try desk.press("4")
      desk.model.editors.append("new")
      desk.select("new")
      #expect(await desk.until { desk.editor("new")?.window != nil })
      await desk.turn()
      try desk.press("2")
      #expect(desk.model.query == "42" && desk.editor("new")?.string == "file new")
      desk.choose("new")
      #expect(await desk.leaves(.editorPalette))
      #expect(desk.editor("new").map(desk.has) == true)
    }

    /// The person clicked in a pane before the file was drawn.
    @Test func aFileDrawnLateTakesTheKeyboardFromNobody() async throws {
      let desk = try await Desk()
      defer { desk.close() }
      await desk.openPalette(over: "a")
      desk.choose("new")
      #expect(await desk.leaves(.editorPalette))
      let composer = try desk.editComposer()
      desk.model.editors.append("new")
      #expect(await desk.until { desk.editor("new")?.window != nil })
      await desk.turn()
      #expect(desk.has(composer))
    }

    /// The person closes what is over the panes and goes on typing, also when another pane was selected
    /// under it.
    @Test(arguments: [WindowOverlay.preferences, .needsYou, .newPane])
    func theSelectedPaneHasTheKeyboardOnceItIsOnTopAgain(overlay: WindowOverlay) async throws {
      let desk = try await Desk()
      defer { desk.close() }
      for paneId in ["a", "b"] {
        desk.client.select("a")
        desk.select("a")
        #expect(desk.editor("a").map(desk.has) == true, "with nothing over it")
        await desk.open(overlay)
        #expect(desk.editor("a").map(desk.has) == false)
        desk.client.select(paneId)
        desk.select(paneId)
        desk.menu.close(overlay)
        #expect(await desk.leaves(overlay))
        #expect(await desk.until { desk.editor(paneId).map(desk.has) == true }, "\(paneId)")
        try desk.press("X")
        #expect(desk.editor(paneId)?.string.contains("X") == true)
      }
    }

    /// An editor pane can be the selected one with the keyboard nowhere, as after a click in the
    /// project panel. A place chosen goes to its text; Escape changes nothing.
    @Test func aChosenPlaceHasTheKeyboardAlsoWhenNothingHadIt() async throws {
      let desk = try await Desk()
      defer { desk.close() }
      desk.window.makeFirstResponder(nil)
      await desk.openPalette(over: "a")
      try desk.press("\u{1B}", code: escape)
      #expect(await desk.leaves(.editorPalette))
      #expect(desk.window.firstResponder === desk.window)
      await desk.openPalette(over: "a")
      desk.choose("a")
      #expect(await desk.leaves(.editorPalette))
      #expect(desk.editor("a").map(desk.has) == true)
    }
  }
#endif
