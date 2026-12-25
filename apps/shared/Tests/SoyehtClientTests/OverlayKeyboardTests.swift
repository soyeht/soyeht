#if os(macOS)
  import AppKit
  import SwiftTerm
  import SwiftUI
  import Testing
  @testable import SoyehtClient

  private let escape: UInt16 = 53
  private let tab: UInt16 = 48
  private let enter: UInt16 = 36

  /// One at a time: they share `LentFieldEditor`.
  @Suite(.serialized) @MainActor struct OverlayKeyboardTests {
    /// The report: Preferences over a pane, with no field of its own in use.
    @Test func nothingTypedOverAPaneReachesItWhileAnOverlayWithNoFieldIsUp() async throws {
      let desk = try await Desk()
      defer { desk.close() }
      let terminal = try #require(desk.terminal)
      let (composer, editor) = (try #require(desk.composer), try #require(desk.editor("a")))
      // A terminal reads keys in a view of its own: what its shell gets is what counts.
      var shell = ""
      let host = TerminalHost(
        client: EngineClient(socket: "/tmp/sn-render-only/engine.sock"), acceptsInput: true,
        sendInput: { shell += String(decoding: $0, as: UTF8.self) })
      terminal.terminalDelegate = host
      desk.window.makeFirstResponder(terminal)
      try desk.press("k")
      #expect(shell == "k" && terminal.terminalDelegate === host, "with no overlay up")
      let holders: [(String, NSView)] = [
        ("terminal", terminal), ("field", composer), ("editor", editor),
      ]
      for (pane, holder) in holders {
        desk.window.makeFirstResponder(holder)
        desk.menu.open(.preferences)
        #expect(desk.window.firstResponder === desk.keyboard, "\(pane): at once")
        #expect(await desk.until { desk.isDrawn(.preferences) })
        for key in ["z", " "] { try desk.press(key) }
        let returns = desk.model.returns
        try desk.press("\r", code: enter)
        #expect(desk.model.returns == returns + 1, "\(pane): Return is the overlay's")
        desk.window.firstResponder?.tryToPerform(#selector(NSText.paste(_:)), with: nil)
        #expect(desk.model.composer == "draft", "\(pane)")
        #expect(shell == "k" && editor.keys == 0 && editor.string == "file a", "\(pane)")
        #expect(desk.window.firstResponder === desk.keyboard, "\(pane)")

        try desk.press("\u{1b}", code: escape)
        #expect(desk.menu.overlay == nil, "\(pane): Escape closes it")
        #expect(await desk.leaves(.preferences))
        #expect(desk.has(holder), "\(pane): the keyboard is back")
      }
      try desk.press("X")
      #expect(editor.string.contains("X") && shell == "k")
    }

    @Test func aFieldOfTheOverlayTakesTheKeysAndThePaneGetsItsOwnBack() async throws {
      let desk = try await Desk()
      defer { desk.close() }
      let composer = try desk.editComposer()
      composer.currentEditor()?.selectedRange = NSRange(location: 2, length: 0)
      desk.menu.open(.needsYou)
      #expect(await desk.until { desk.field("Search").map(desk.has) == true })
      try desk.press("z")
      try desk.press("\u{F701}", code: 125, [.function, .numericPad])
      #expect(desk.model.query == "z" && desk.model.composer == "draft")
      #expect(desk.model.arrows == 1)
      try desk.press("\r", code: enter)
      #expect(desk.model.returns == 0, "the field answers its own Return")

      // A pane that asks for the keyboard while the overlay is up does not keep it.
      desk.window.makeFirstResponder(desk.terminal)
      try desk.press("y")
      #expect(desk.model.composer == "draft")
      #expect(desk.window.firstResponder === desk.keyboard)

      try desk.press("w", code: 13, .command)
      #expect(desk.menu.overlay == nil)
      #expect(await desk.leaves(.needsYou))
      #expect(desk.has(composer))
      try desk.press("X")
      #expect(desk.model.composer == "drXaft", "the caret is where it was")
    }

    @Test func anOverlayClosedAsItsFieldAsksForTheKeyboardStillGivesItBack() async throws {
      let desk = try await Desk()
      defer { desk.close() }
      let composer = try desk.editComposer()
      // The moment is SwiftUI's, so it is looked for and not made. Other work of the main actor can fill
      // it, hence the loop. On a system that gives the keyboard as it is asked for there is none, and
      // the last line fails.
      let deadline = ContinuousClock.now + .seconds(20)
      var between = false
      while !between, ContinuousClock.now < deadline {
        desk.model.fieldAsked = false
        desk.menu.open(.needsYou)
        while !desk.model.fieldAsked, ContinuousClock.now < deadline { await Task.yield() }
        between = desk.model.fieldAsked && desk.field("Search").map(desk.has) == false
        desk.menu.close(.needsYou)
        #expect(await desk.leaves(.needsYou))
        #expect(desk.has(composer))
      }
      #expect(between)
    }

    @Test func aPaneThatTakesTheKeyboardUnderAnOverlayLosesItWithoutAKey() async throws {
      let desk = try await Desk()
      defer { desk.close() }
      await desk.open(.preferences)
      desk.window.makeFirstResponder(desk.composer)
      #expect(await desk.until { desk.window.firstResponder === desk.keyboard })
      try desk.press("\t", code: tab)
      #expect(!desk.has(try #require(desk.composer)), "Tab does not walk into a pane")
      try desk.press("q")
      #expect(desk.model.query == "q", "it goes to the overlay's field")
    }

    /// A question of the app is a sheet, over a pane or over an overlay.
    @Test func aQuestionLeavesTheKeyboardWithWhatItCameOver() async throws {
      let desk = try await Desk()
      defer { desk.close() }
      let composer = try desk.editComposer()
      desk.menu.reportSheet(attached: true, by: desk.view)
      #expect(!desk.menu.open(.preferences) && desk.has(composer), "no overlay opens under it")
      desk.menu.reportSheet(attached: false, by: desk.view)
      #expect(desk.menu.panesTakeKeys)

      await desk.open(.preferences)
      desk.menu.reportSheet(attached: true, by: desk.view)
      desk.window.makeFirstResponder(composer)
      #expect(await desk.until { desk.window.firstResponder === desk.keyboard }, "nor a pane")
      desk.menu.reportSheet(attached: false, by: desk.view)
      try desk.press("z")
      #expect(desk.model.composer == "draft" && desk.menu.overlay == .preferences)
      try desk.press("\u{1b}", code: escape)
      #expect(desk.menu.overlay == nil && desk.has(composer))
    }

    @Test func aCommandKeyGoesToTheOverlayAndNotToAButtonBehindIt() async throws {
      let desk = try await Desk()
      defer { desk.close() }
      try desk.press("\r", code: enter, .command)
      #expect(desk.model.paneButton == 1, "with no overlay up")
      await desk.open(.preferences)
      try desk.press("\r", code: enter, .command)
      try desk.press("k", code: 40, .command)
      #expect(desk.model.paneButton == 1)
      #expect(desk.model.overlayButton == 1, "one key for both: the overlay's, once")
    }

    @Test func theSlideShowReadsItsOwnPlainKeys() async throws {
      let desk = try await Desk()
      defer { desk.close() }
      desk.window.makeFirstResponder(desk.composer)
      desk.menu.open(.slideShow)
      try desk.press("\u{1b}", code: escape)
      #expect(desk.menu.overlay == .slideShow, "it ends itself")
      try desk.press("z")
      #expect(desk.model.composer == "draft")
    }

    @Test func onlyAClickInAPaneTakesTheKeyboardFromTheNewPaneForm() async throws {
      let desk = try await Desk()
      defer { desk.close() }
      let keyboard = try #require(desk.keyboard)
      desk.window.makeFirstResponder(desk.terminal)
      desk.menu.open(.newPane)
      #expect(desk.window.firstResponder === keyboard)
      desk.window.makeFirstResponder(desk.composer)
      keyboard.keyboardMoved(byClick: false)
      #expect(desk.window.firstResponder === keyboard)
      #expect(await desk.until { desk.isDrawn(.newPane) && desk.field("Prompt") != nil })
      desk.window.makeFirstResponder(desk.field("Prompt"))
      try desk.press("q")
      #expect(
        desk.model.prompt == "q", "the form's own field, with panes drawn before and after it")

      desk.window.makeFirstResponder(desk.window.contentView)
      keyboard.keyboardMoved(byClick: true)
      #expect(!desk.menu.panesTakeKeys, "a click on what takes no text")
      desk.window.makeFirstResponder(desk.composer)
      keyboard.keyboardMoved(byClick: true)
      #expect(desk.menu.panesTakeKeys && desk.menu.newPaneForm)
      try desk.press("X")
      #expect(desk.model.composer.contains("X"))
      desk.menu.close(.newPane)
      #expect(desk.has(try #require(desk.composer)), "the keyboard stays where the person took it")

      desk.menu.open(.newPane)
      try desk.press("\u{1b}", code: escape)
      #expect(!desk.menu.newPaneForm, "Escape closes it with no engine to ask")
    }

    /// The other tests hand the key to `filter` themselves.
    @Test func theApplicationHandsAKeyToTheOverlaysMonitor() async throws {
      let desk = try await Desk()
      defer { desk.close() }
      await desk.open(.preferences)
      NSApp.sendEvent(try keyPress("\u{1b}", code: escape, in: desk.window))
      #expect(desk.menu.overlay == nil)
    }

    /// The form of a new pane goes with its draft: its field is out of the window, and the keyboard
    /// with nobody, when the rule hears of it.
    @Test func aFormThatLeavesBeforeTheRuleClosesStillGivesTheKeyboardBack() async throws {
      let desk = try await Desk()
      defer { desk.close() }
      let composer = try desk.editComposer()
      await desk.open(.newPane)
      desk.window.makeFirstResponder(desk.field("Prompt"))
      desk.model.formLeft = true
      #expect(await desk.until { !desk.menu.newPaneForm })
      #expect(await desk.leaves(.newPane))
      #expect(desk.has(composer))

      // In the same turn, before this view has seen that the keyboard is with nobody.
      desk.model.formLeft = false
      await desk.open(.newPane)
      desk.window.makeFirstResponder(desk.field("Prompt"))
      desk.window.makeFirstResponder(nil)
      desk.menu.close(.newPane)
      #expect(desk.has(composer), "at once")
    }

    /// A pane's text view is still its window's first responder under a sheet, and the composer's
    /// monitor hears every window.
    @Test func thePanesOwnKeysAskTheRule() throws {
      let window = KeyWindow(
        contentRect: NSRect(x: 0, y: 0, width: 200, height: 100), styleMask: [.titled],
        backing: .buffered, defer: false)
      window.isReleasedWhenClosed = false
      defer { window.close() }
      let (menu, view) = (PaneMenuAvailability(), UUID())
      let reference = WindowReference()
      reference.window = window
      menu.report(PaneWindowFacts(destination: .agents), by: view)
      window.contentView?.addSubview(OverlayKeyboardView(rule: menu))
      let text = EditorKeyCommandTextView(frame: NSRect(x: 0, y: 0, width: 200, height: 100))
      window.contentView?.addSubview(text)
      var toggles = 0
      text.onToggleSoftWrap = { toggles += 1 }
      let softWrap = try keyPress("z", code: 6, [.command, .option], in: window)
      func acts() -> [Bool] {
        window.makeFirstResponder(text)
        let before = toggles
        let took = text.performKeyEquivalent(with: softWrap)
        #expect(took == (toggles > before))
        return [took, reference.takesKey(of: ObjectIdentifier(window))]
      }
      #expect(acts() == [true, true])
      menu.reportSheet(attached: true, by: view)
      #expect(acts() == [false, false], "under a sheet")
      menu.reportSheet(attached: false, by: view)
      menu.open(.preferences)
      #expect(acts() == [false, false], "under an overlay")
      menu.close(.preferences)
      window.isKey = false
      #expect(acts() == [false, true], "another window is typed in")
      #expect(!reference.takesKey(of: ObjectIdentifier(menu)))
    }

    /// The actions of a pane, drawn over its card: a menu in the window of the panes.
    @Test func aPanesMenuTakesNoKeyUnderAnOverlayAndCloses() async throws {
      _ = NSApplication.shared
      let menu = PaneMenuAvailability()
      menu.report(PaneWindowFacts(destination: .agents), by: UUID())
      var (chosen, closed) = (0, 0)
      let (own, other) = (KeyWindow(), KeyWindow())
      for window in [own, other] { window.isReleasedWhenClosed = false }
      defer { for window in [own, other] { window.close() } }
      own.contentView = NSHostingView(
        rootView: FloatingMenuOverlay(choices: [FloatingMenuChoice("One") { chosen += 1 }]) {
          closed += 1
        }
        .overlaysTakeTheKeyboard(menu).environment(menu))
      own.contentView?.layoutSubtreeIfNeeded()
      let choose = try keyPress("\r", code: enter, in: own)
      #expect(
        await settles(within: 10000) {
          NSApp.sendEvent(choose)
          return chosen > 0
        })
      chosen = 0
      for key in [
        try keyPress("\r", code: enter, in: other), try keyPress("\u{1b}", code: escape, in: other),
      ] {
        NSApp.sendEvent(key)
      }
      #expect(chosen == 0 && closed == 0, "a key of another window")

      menu.open(.preferences)
      NSApp.sendEvent(choose)
      #expect(chosen == 0, "in the same turn, before the menu has gone")
      #expect(await settles(within: 10000) { closed == 1 })
      NSApp.sendEvent(try keyPress("\u{1b}", code: escape, in: own))
      #expect(menu.overlay == nil && closed == 1, "Escape is the overlay's")
    }

    /// The system can tell of a change of the first responder after the menu has opened, and the menu
    /// of another pane can go after it.
    @Test func onlyAMoveIntoTheFormTakesTheKeysFromAPanesOpenMenu() async throws {
      let desk = try await Desk()
      defer { desk.close() }
      let keyboard = try #require(desk.keyboard)
      await desk.open(.newPane)
      desk.window.makeFirstResponder(desk.field("Prompt"))
      await desk.turn()
      let before = keyboard.moves
      #expect(before > 0 && desk.menu.keyboardOverlay == .newPane)
      desk.model.actions = true
      #expect(await desk.until { desk.menu.panesTakeKeys })
      keyboard.keyboardMoved(byClick: false, move: before)
      #expect(desk.menu.panesTakeKeys, "told late of what was before the menu")

      #expect(desk.menu.paneMenuOpened(), "the menu of another pane")
      keyboard.paneMenuClosed()
      #expect(desk.menu.panesTakeKeys && desk.model.actions, "one of the two is still open")

      desk.window.makeFirstResponder(desk.composer)
      desk.window.makeFirstResponder(desk.field("Prompt"))
      #expect(await desk.until { desk.menu.keyboardOverlay == .newPane && !desk.model.actions })
    }

    /// The form keeps its place and gets the keys back, whether a field of it had them or none did.
    @Test func aPanesMenuOpenedBesideTheNewPaneFormHasTheKeysUntilItCloses() async throws {
      let desk = try await Desk()
      defer { desk.close() }
      let composer = try desk.editComposer()
      func send(_ characters: String, _ code: UInt16) throws {
        NSApp.sendEvent(try keyPress(characters, code: code, in: desk.window))
      }
      for field in [true, false] {
        await desk.open(.newPane)
        if field { desk.window.makeFirstResponder(desk.field("Prompt")) }
        desk.model.chosen = ""
        desk.model.actions = true
        #expect(await desk.until { desk.menu.panesTakeKeys }, "field: \(field)")
        try send("\u{F701}", 125)
        #expect(
          await desk.until {
            try? send("\r", enter)
            return desk.model.chosen == "Two"
          }, "the arrow, then Return")
        try send("\u{1b}", escape)
        #expect(!desk.model.actions && desk.menu.newPaneForm, "Escape is the menu's")
        #expect(await desk.until { desk.menu.keyboardOverlay == .newPane })

        // Something comes over both: the menu goes, and what had the keys has them after.
        desk.model.actions = true
        #expect(await desk.until { desk.menu.panesTakeKeys }, "field: \(field)")
        await desk.open(.preferences)
        #expect(await desk.until { !desk.model.actions })
        desk.model.actions = true
        #expect(await desk.until { !desk.model.actions }, "none opens under it")
        desk.menu.close(.preferences)
        #expect(await desk.leaves(.preferences))
        #expect(desk.menu.keyboardOverlay == .newPane, "field: \(field)")
        try send("\u{1b}", escape)
        #expect(!desk.menu.newPaneForm, "Escape is the form's again")
        #expect(await desk.leaves(.newPane))
        #expect(desk.has(composer))
      }

      await desk.open(.newPane)
      desk.model.actions = true
      #expect(await desk.until { desk.menu.panesTakeKeys })
      desk.window.makeFirstResponder(composer)
      try #require(desk.keyboard).keyboardMoved(byClick: true)
      desk.model.actionsLeft = false
      desk.model.actions = false
      #expect(await desk.until { desk.model.actionsLeft })
      await desk.turn()
      #expect(desk.menu.panesTakeKeys && desk.has(composer), "a click in a pane keeps them there")
    }

    /// The window has an edit of a pane to undo and one to redo behind the overlay's field.
    @Test func theFieldOfAnOverlayUndoesOnlyWhatWasTypedInIt() async throws {
      let desk = try await Desk()
      defer { desk.close() }
      let panes = try #require(desk.window.undoManager)
      panes.groupsByEvent = false
      func edit(_ change: Int) {
        panes.beginUndoGrouping()
        panes.registerUndo(withTarget: desk.model) { model in
          model.paneButton = change
          panes.registerUndo(withTarget: model) { $0.paneButton = -change }
        }
        panes.endUndoGrouping()
      }
      edit(1)
      edit(2)
      panes.undo()
      #expect(desk.model.paneButton == 2 && panes.canUndo && panes.canRedo)
      desk.menu.open(.needsYou)
      #expect(await desk.until { desk.field("Search").map(desk.has) == true })
      try desk.press("z")
      #expect(desk.model.query == "z")
      // The undo of a key is there once its event is over.
      await desk.turn()
      for _ in 0..<3 { NSApplication.replayInField(.undo, of: desk.window) }
      #expect(await desk.until { desk.model.query.isEmpty }, "SwiftUI hears of it")
      for _ in 0..<3 { NSApplication.replayInField(.redo, of: desk.window) }
      #expect(desk.model.paneButton == 2 && panes.canUndo && panes.canRedo, "the panes' text")

      panes.removeAllActions()
      NSApplication.replayInField(.redo, of: desk.window)
      #expect(await desk.until { desk.model.query == "z" }, "with none of a pane's to redo")
      edit(3)
      desk.menu.close(.needsYou)
      #expect(await desk.leaves(.needsYou))
      desk.menu.open(.preferences)
      NSApplication.replayInField(.undo, of: desk.window)
      #expect(desk.model.paneButton == 2, "an overlay with no field in use")
    }

    @Test func aStrayKeyPressesNoRowOfAPopover() throws {
      _ = NSApplication.shared
      let window = NSWindow(
        contentRect: NSRect(x: 0, y: 0, width: 200, height: 100), styleMask: [.titled],
        backing: .buffered, defer: false)
      window.isReleasedWhenClosed = false
      defer { window.close() }
      let reader = StrayKeyView()
      window.contentView?.addSubview(reader)
      func event(_ code: UInt16, of number: Int) throws -> NSEvent {
        try #require(
          NSEvent.keyEvent(
            with: .keyDown, location: .zero, modifierFlags: [], timestamp: 0, windowNumber: number,
            context: nil, characters: " ", charactersIgnoringModifiers: " ", isARepeat: false,
            keyCode: code))
      }
      let space = try event(49, of: window.windowNumber)
      #expect(reader.filter(space) == nil)
      #expect(reader.filter(try event(tab, of: window.windowNumber)) != nil)
      #expect(reader.filter(space) != nil, "the row the person moved to")
    }
  }
#endif
