#if os(macOS)
  import AppKit
  import SwiftTerm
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
      let text = try desk.edit("a")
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
      let (text, keyboard) = try desk.editWatched("a")
      let other = try #require(desk.editor("b"))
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
      let (text, keyboard) = try desk.editWatched("a", chosen: true)
      #expect(keyboard.monitor == nil, "nothing is asked for")
      desk.menu.asks(for: \.closingPane)
      #expect(keyboard.monitor != nil, "in the same turn")
      for key in ["4", "\r"] { try desk.press(key) }
      #expect(text.keys == 0 && desk.has(text), "the keyboard stays, for when it is answered")
      let quit = try keyPress("q", code: 12, .command, in: desk.window)
      #expect(keyboard.filter(quit) === quit, "the application's")
      desk.select("a")
      #expect(keyboard.monitor == nil)
      try desk.press("X")
      #expect(text.keys == 1 && text.string.contains("X"))
    }

    /// The text is without the keyboard no longer than the limit, and what waited goes nowhere.
    @Test func aFieldThatNeverComesGivesTheTextItsKeyboardBack() async throws {
      let desk = try await Desk()
      defer { desk.close() }
      let (text, keyboard) = try desk.editWatched("a")
      keyboard.fieldComing()
      try desk.press("4")
      #expect(await desk.until { desk.clock.begun == 1 })
      #expect(desk.window.firstResponder === keyboard && text.keys == 0)
      desk.clock.pass(0)
      #expect(await desk.until { desk.has(text) })
      #expect(keyboard.monitor == nil)
      try desk.press("X")
      #expect(text.keys == 1 && text.string.contains("X") && !text.string.contains("4"))

      keyboard.fieldComing()
      #expect(keyboard.acceptsFirstResponder)
      keyboard.removeFromSuperview()
      #expect(!keyboard.acceptsFirstResponder && keyboard.monitor == nil, "out of the window")
    }

    /// The system may never attach a sheet, and a window without a key would be worse than the leak.
    @Test func aSheetThatNeverComesGivesThePaneItsKeysBackUntilTheNextIsAskedFor() async throws {
      let desk = try await Desk()
      defer { desk.close() }
      let (text, keyboard) = try desk.editWatched("a", chosen: true)
      for earlier in 0...1 {
        desk.menu.asks(for: \.closingPane)
        #expect(keyboard.monitor != nil)
        try desk.press("4")
        #expect(text.keys == earlier)
        #expect(await desk.until { desk.clock.begun == earlier + 1 })
        #expect(!desk.menu.panesTakeKeys)
        desk.clock.pass(earlier)
        #expect(await desk.until { desk.menu.panesTakeKeys })
        #expect(keyboard.monitor == nil)
        try desk.press("X")
        #expect(text.keys == earlier + 1)
      }
      #expect(!text.string.contains("4"))
    }

    @Test func everyRequestForASheetHasTheWholeLimit() async {
      let (clock, view) = (StoppedClock(), UUID())
      let menu = clock.menu()
      let shown = PaneWindowFacts(destination: .agents)
      menu.report(shown, by: view)
      menu.asks(for: \.closingPane)
      #expect(await settles(within: 10000) { clock.begun == 1 })
      menu.asks(for: \.closingWorkspace)
      #expect(await settles(within: 10000) { clock.begun == 2 })
      clock.pass(0)
      #expect(await settles(within: 10000) { clock.ended == 1 })
      for _ in 0..<20 { await Task.yield() }
      #expect(!menu.panesTakeKeys, "the time of the first is not the second's")
      clock.pass(1)
      #expect(await settles(within: 10000) { menu.panesTakeKeys && menu.allows(.showsSheet) })

      // It comes after all, and goes while the window still says it asks.
      menu.reportSheet(attached: true, by: view)
      #expect(!menu.panesTakeKeys && !menu.allows(.showsSheet))
      menu.reportSheet(attached: false, by: view)
      #expect(!menu.panesTakeKeys)
      #expect(await settles(within: 10000) { clock.begun == 3 })
      clock.pass(2)
      #expect(await settles(within: 10000) { menu.panesTakeKeys })
      menu.report(shown, by: view)
      #expect(menu.panesTakeKeys && clock.begun == 3, "nothing is asked for")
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

    /// The client selects the tab beside a closed one before the engine has answered.
    @Test func theTabBesideAClosedOneHasTheKeyboardAtOnce() async throws {
      let desk = try await Desk()
      defer { desk.close() }
      let (text, other) = (try #require(desk.editor("a")), try #require(desk.editor("b")))
      desk.client.select("a")
      desk.select("a")
      #expect(desk.has(text))
      desk.menu.paneCloses("a")
      desk.client.select("b")
      #expect(desk.has(other), "in the same step")
      try desk.press("X")
      #expect(other.string.contains("X") && text.keys == 0)

      // What is given back after an overlay is what had it, not the pane that is closing.
      desk.select("b")
      await desk.open(.preferences)
      try desk.press("\u{1B}", code: escape)
      #expect(await desk.leaves(.preferences))
      #expect(desk.has(other))
    }

    /// The terminal of the desk with the keyboard, and what its shell got. The engine answers a close
    /// with `answer`.
    private func terminalPane(
      on desk: Desk, answer: @escaping @MainActor (Shell) async throws -> Void
    ) throws -> (TerminalView, Shell) {
      let terminal = try #require(desk.terminal)
      let shell = Shell(client: desk.client)
      terminal.terminalDelegate = shell.host
      desk.client.upsertPane(PaneLayoutFixture.pane("pane-a", workspace: "w", mode: .terminal))
      desk.client.moveSelection(to: "pane-a")
      desk.client.connected = true
      desk.client.requestStub = { method, _ in
        guard method == .paneClose else { throw ClientFailure.remote("internal_error", "Not here") }
        shell.closes += 1
        try await answer(shell)
        return .object([:])
      }
      desk.select("pane-a")
      desk.window.makeFirstResponder(terminal)
      return (terminal, shell)
    }

    @MainActor private final class Shell {
      var typed = ""
      var closes = 0
      /// The engine may answer.
      var answers = false
      private(set) var host: TerminalHost?

      init(client: EngineClient) {
        host = TerminalHost(
          client: client, acceptsInput: true,
          sendInput: { [unowned self] in self.typed += String(decoding: $0, as: UTF8.self) })
      }

      func untilAnswers() async throws {
        while !answers { try await Task.sleep(for: .milliseconds(5)) }
      }
    }

    /// Of any kind: a terminal has no tab beside it and nothing to save.
    @Test func aPaneTheEngineRefusesToCloseHasTheKeyboardBack() async throws {
      let desk = try await Desk()
      defer { desk.close() }
      let (terminal, shell) = try terminalPane(on: desk) { shell in
        try await shell.untilAnswers()
        throw ClientFailure.remote("internal_error", "Engine failed")
      }
      desk.menu.closePane("pane-a", on: desk.client)
      #expect(desk.window.firstResponder === desk.keyboard, "in the same turn")
      #expect(await desk.until { shell.closes == 1 })
      try desk.press("x")
      #expect(shell.typed.isEmpty, "the engine has not answered")
      shell.answers = true
      #expect(await desk.until { desk.has(terminal) })
      try desk.press("y")
      #expect(shell.typed == "y")
    }

    /// The pane selected next may be one whose view takes no keyboard by itself, as an agent.
    @Test func theKeyboardIsHeldForNoPaneThatIsGone() async throws {
      let desk = try await Desk()
      defer { desk.close() }
      let (terminal, shell) = try terminalPane(on: desk) { try await $0.untilAnswers() }
      let keyboard = try #require(desk.keyboard)
      desk.menu.closePane("pane-a", on: desk.client)
      #expect(desk.window.firstResponder === keyboard && keyboard.acceptsFirstResponder)
      shell.answers = true
      #expect(await desk.until { desk.window.firstResponder === desk.window })
      #expect(!keyboard.acceptsFirstResponder && !desk.has(terminal), "Tab does not land on it")
    }

    /// The find bar had the keyboard and closes under an overlay: there is no field to give it back to.
    @Test func theTextHasTheKeyboardWhenWhatHadItIsGone() async throws {
      let desk = try await Desk()
      defer { desk.close() }
      desk.client.select("a")
      desk.select("a")
      let text = try desk.edit("a")
      text.openFind(desk.findBar, replace: false, selection: nil)
      #expect(await desk.until { desk.field("Find").map(desk.has) == true })
      await desk.open(.preferences)
      desk.findBar.close()
      #expect(await desk.until { desk.field("Find") == nil })
      #expect(desk.window.firstResponder === desk.keyboard)
      desk.menu.close(.preferences)
      #expect(await desk.leaves(.preferences))
      #expect(desk.has(text))
      try desk.press("X")
      #expect(text.string.contains("X"))
    }

    @Test func aPaneHasTheKeyboardBackAtTheFirstTryThatFails() async throws {
      let desk = try await Desk()
      defer { desk.close() }
      let (terminal, shell) = try terminalPane(on: desk) { shell in
        if shell.closes == 1 { throw ClientFailure.requestTimeout("close") }
        try await shell.untilAnswers()
      }
      desk.menu.closePane("pane-a", on: desk.client)
      #expect(desk.window.firstResponder === desk.keyboard)
      #expect(await desk.until { shell.closes == 2 })
      #expect(desk.has(terminal), "the second try is on its way")
      try desk.press("y")
      #expect(shell.typed == "y")
      shell.answers = true
    }

    @Test func aPaneKeepsTheKeyboardWhileTheConnectionIsDown() async throws {
      let desk = try await Desk()
      defer { desk.close() }
      let (terminal, shell) = try terminalPane(on: desk) { _ in
        throw ClientFailure.remote("internal_error", "Engine failed")
      }
      desk.client.connected = false
      desk.menu.closePane("pane-a", on: desk.client)
      #expect(desk.has(terminal))
      try desk.press("y")
      #expect(shell.typed == "y")
    }
  }
#endif
