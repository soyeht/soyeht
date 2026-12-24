#if os(macOS)
  import AppKit
  import SwiftTerm
  import SwiftUI
  import Testing
  @testable import SoyehtClient

  /// SwiftUI lends one text editor to the fields of every window of the process, so a test in
  /// another window takes it from a field in this one; the application has one window. A test that
  /// needs it across a wait holds it, and one that types into a field waits until nobody does.
  @MainActor enum LentFieldEditor {
    static var held = false

    static func free() async throws {
      while held { try await Task.sleep(for: .milliseconds(10)) }
    }
  }

  /// Two panes that take keys in different ways, as SwiftUI and AppKit draw them, a button of a
  /// pane with a key of its own, and an overlay with a text field.
  @MainActor private final class Desk {
    let window: NSWindow
    let menu = PaneMenuAvailability()
    let view = UUID()
    let model = Model()

    @Observable final class Model {
      var composer = "draft"
      var query = ""
      var submitted = ""
      var arrows = 0
      var paneButton = 0
      var overlayButton = 0
      var returns = 0
      var prompt = ""
      /// The form left the window by itself, as when its draft goes, and the rule hears of it after.
      var formLeft = false
      /// The overlay's field has asked for the keyboard; SwiftUI gives it a moment later.
      var fieldAsked = false
      /// The actions of the pane are up, over its card.
      var actions = false
      var actionsLeft = false
      var chosen = ""
      /// The editor panes drawn, each a text named after its pane.
      var editors = ["a", "b"]
    }

    struct Editor: NSViewRepresentable {
      let paneId: String

      func makeNSView(context: Context) -> NSScrollView {
        let text = EditorKeyCommandTextView(frame: NSRect(x: 0, y: 0, width: 200, height: 40))
        text.string = "file \(paneId)"
        text.paneId = paneId
        let scroll = NSScrollView()
        scroll.documentView = text
        return scroll
      }

      func updateNSView(_ view: NSScrollView, context: Context) {}
    }

    struct Panes: View {
      @Bindable var model: Model
      let menu: PaneMenuAvailability
      let client: EngineClient

      var body: some View {
        ScrollView {
          VStack {
            if menu.newPaneForm, !model.formLeft {
              TextField("Prompt", text: $model.prompt).newPaneOverlay(in: menu)
            }
            MacTerminal(client: client, paneId: "pane-a").frame(height: 120)
            ForEach(model.editors, id: \.self) { Editor(paneId: $0).frame(height: 40) }
            TextField("Composer", text: $model.composer)
            Button("Send") { model.paneButton += 1 }
              .keyboardShortcut(.return, modifiers: .command)
          }
        }
        .clipShape(Capsule()).shadow(radius: 4)
        .overlay {
          if model.actions {
            FloatingMenuOverlay(
              choices: ["One", "Two"].map { name in
                FloatingMenuChoice(name) { model.chosen = name }
              }
            ) { model.actions = false }
            .onDisappear { model.actionsLeft = true }
          }
        }
      }
    }

    struct Overlay: View {
      @Bindable var model: Model
      let focuses: Bool
      @FocusState private var focused: Bool

      var body: some View {
        // As the overlays of the window are drawn: what scrolls and what is clipped nest the views.
        ScrollView {
          VStack {
            TextField("Search", text: $model.query)
              .focused($focused)
              .onSubmit { model.submitted = model.query }
              .onKeyPress(.downArrow) {
                model.arrows += 1
                return .handled
              }
            Button("Go") { model.overlayButton += 1 }
              .overlayShortcut(EditorShortcut(key: "\r")) { model.overlayButton += 1 }
            Button("Off") {}
              .overlayShortcut(EditorShortcut(key: "k")) { model.overlayButton += 10 }
              .disabled(true)
          }
        }
        .clipShape(Capsule()).shadow(radius: 4)
        .overlayReturn { model.returns += 1 }
        .task {
          guard focuses else { return }
          focused = true
          model.fieldAsked = true
        }
      }
    }

    /// The overlays are drawn from a body, as the window's are, so that a change of `menu` is seen.
    struct Room: View {
      let model: Model
      let menu: PaneMenuAvailability
      let client: EngineClient

      var body: some View {
        Panes(model: model, menu: menu, client: client)
          .frame(width: 800, height: 400)
          .windowOverlay(.needsYou, in: menu) { Overlay(model: model, focuses: true) }
          .windowOverlay(.editorPalette, in: menu) { Overlay(model: model, focuses: true) }
          .windowOverlay(.preferences, in: menu) { Overlay(model: model, focuses: false) }
          .overlaysTakeTheKeyboard(menu)
          .onChange(of: model.formLeft) { _, left in if left { menu.close(.newPane) } }
      }
    }

    /// Nothing after the editor is held can throw, so the `close` of the test always gives it back.
    init() async throws {
      try await LentFieldEditor.free()
      LentFieldEditor.held = true
      _ = NSApplication.shared
      PaneInteriorRendering.registerFonts()
      window = NSWindow(
        contentRect: NSRect(x: 0, y: 0, width: 800, height: 400),
        styleMask: [.titled, .resizable], backing: .buffered, defer: false)
      window.isReleasedWhenClosed = false
      menu.report(PaneWindowFacts(destination: .agents), by: view)
      let client = EngineClient(socket: "/tmp/sn-render-only/engine.sock")
      window.contentView = NSHostingView(
        rootView: Room(model: model, menu: menu, client: client).environment(menu))
      #expect(await until { keyboard?.window != nil && terminal != nil && composer != nil })
    }

    func close() {
      window.close()
      LentFieldEditor.held = false
    }

    func until(_ condition: () -> Bool) async -> Bool {
      window.contentView?.layoutSubtreeIfNeeded()
      return await settles(within: 10000, condition)
    }

    /// Opens `overlay` and waits until it is in the window.
    func open(_ overlay: WindowOverlay) async {
      menu.open(overlay)
      #expect(await until { isDrawn(overlay) })
    }

    func isDrawn(_ overlay: WindowOverlay) -> Bool {
      menu.overlayEdges.object(forKey: OverlayEdge.key(overlay, isTop: true))?.window != nil
    }

    /// Waits until `overlay` has left the window and what its leaving put off to a later turn of the
    /// main queue is done.
    func leaves(_ overlay: WindowOverlay) async -> Bool {
      guard await until({ !isDrawn(overlay) }) else { return false }
      await turn()
      return true
    }

    /// One turn of the main queue.
    func turn() async {
      await withCheckedContinuation { done in DispatchQueue.main.async { done.resume() } }
    }

    func find<V: NSView>(_ type: V.Type, where matches: (V) -> Bool = { _ in true }) -> V? {
      var left = [window.contentView].compactMap(\.self)
      while let view = left.popLast() {
        if let found = view as? V, matches(found) { return found }
        left += view.subviews.reversed()
      }
      return nil
    }

    var keyboard: OverlayKeyboardView? { find(OverlayKeyboardView.self) }
    var terminal: TerminalView? { find(TerminalView.self) }
    var composer: NSTextField? { field("Composer") }

    func editor(_ paneId: String) -> EditorKeyCommandTextView? {
      find(EditorKeyCommandTextView.self) { $0.paneId == paneId }
    }

    func select(_ paneId: String) {
      var facts = PaneWindowFacts(destination: .agents)
      facts.selectedPaneId = paneId
      menu.report(facts, by: view)
    }

    /// The editor palette over the pane `selected`, with the keyboard in its field.
    func openPalette(over selected: String) async {
      select(selected)
      menu.open(.editorPalette)
      #expect(await until { field("Search").map(has) == true })
    }

    /// The composer, with the keyboard.
    func editComposer() throws -> NSTextField {
      let composer = try #require(composer)
      window.makeFirstResponder(composer)
      return composer
    }

    func field(_ name: String) -> NSTextField? {
      find(NSTextField.self) { $0.placeholderString == name }
    }

    /// Whether `view`, or the editor AppKit lends it, has the keyboard.
    func has(_ view: NSView) -> Bool {
      let responder = window.firstResponder
      return responder === view || (responder as? NSTextView)?.delegate === view
    }

    /// As the application hands a key on: the monitors first, then the window.
    func press(
      _ characters: String, code: UInt16 = 0, _ flags: NSEvent.ModifierFlags = []
    ) throws {
      let event = try keyPress(characters, code: code, flags, in: window)
      guard let left = try #require(keyboard).filter(event) else { return }
      if flags.contains(.command), window.performKeyEquivalent(with: left) { return }
      window.sendEvent(left)
    }
  }

  /// A button of the rail, as the system's keyboard navigation gives it the keyboard.
  private final class RailButton: NSView {
    override var acceptsFirstResponder: Bool { true }
  }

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
      let composer = try #require(desk.composer)
      for (pane, holder) in [("terminal", terminal as NSView), ("field", composer)] {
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
        #expect(desk.window.firstResponder === desk.keyboard, "\(pane)")

        try desk.press("\u{1b}", code: escape)
        #expect(desk.menu.overlay == nil, "\(pane): Escape closes it")
        #expect(await desk.leaves(.preferences))
        #expect(desk.has(holder), "\(pane): the keyboard is back")
      }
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

    /// A line and a symbol are places in the file that is open, and move its caret under the palette.
    @Test(arguments: [("a line", 0), ("a symbol", 5)])
    func aPlaceChosenInThePaletteHasTheKeyboardAtItsCaret(what: String, place: Int) async throws {
      let desk = try await Desk()
      defer { desk.close() }
      let text = try #require(desk.editor("a"))
      desk.window.makeFirstResponder(text)
      await desk.openPalette(over: "a")
      text.setSelectedRange(NSRange(location: place, length: 0))
      desk.menu.close(.editorPalette, choosing: "a")
      #expect(await desk.leaves(.editorPalette))
      try desk.press("X")
      var expected = "file a"
      expected.insert("X", at: expected.index(expected.startIndex, offsetBy: place))
      #expect(text.string == expected, "\(what)")
    }

    @Test func escapeInThePaletteGivesTheEditorItsKeyboardBack() async throws {
      let desk = try await Desk()
      defer { desk.close() }
      let text = try #require(desk.editor("a"))
      desk.window.makeFirstResponder(text)
      text.setSelectedRange(NSRange(location: 4, length: 0))
      await desk.openPalette(over: "a")
      try desk.press("\u{1B}", code: escape)
      #expect(desk.menu.overlay == nil)
      #expect(await desk.leaves(.editorPalette))
      try desk.press("X")
      #expect(text.string == "fileX a")
    }

    /// The file is a tab that is drawn already, or comes after the palette is gone.
    @Test(arguments: ["b", "new"])
    func aFileOpenedFromThePaletteHasTheKeyboard(paneId: String) async throws {
      let desk = try await Desk()
      defer { desk.close() }
      desk.window.makeFirstResponder(desk.terminal)
      await desk.openPalette(over: "pane-a")
      desk.menu.close(.editorPalette, choosing: paneId)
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
      desk.window.makeFirstResponder(try #require(desk.editor("a")))
      await desk.openPalette(over: "a")
      desk.menu.close(.editorPalette, choosing: "a")
      desk.window.makeFirstResponder(rail)
      #expect(await desk.leaves(.editorPalette))
      #expect(desk.editor("a").map(desk.has) == true, "it got it as the palette's field went")

      desk.window.makeFirstResponder(rail)
      await desk.openPalette(over: "a")
      try desk.press("\u{1B}", code: escape)
      #expect(await desk.leaves(.editorPalette))
      #expect(desk.window.firstResponder === rail, "Escape changes nothing")
      await desk.openPalette(over: "a")
      desk.menu.close(.editorPalette, choosing: "a")
      #expect(desk.editor("a").map(desk.has) == true, "it had it before the palette")

      await desk.openPalette(over: "a")
      desk.menu.close(.editorPalette, choosing: "new")
      desk.window.makeFirstResponder(rail)
      desk.model.editors.append("new")
      #expect(await desk.until { desk.editor("new").map(desk.has) == true }, "drawn later")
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

    @Test func aFileDrawnUnderThePaletteLeavesTheKeyboardInItsField() async throws {
      let desk = try await Desk()
      defer { desk.close() }
      desk.window.makeFirstResponder(try #require(desk.editor("a")))
      await desk.openPalette(over: "a")
      try desk.press("4")
      desk.model.editors.append("new")
      desk.select("new")
      #expect(await desk.until { desk.editor("new")?.window != nil })
      await desk.turn()
      try desk.press("2")
      #expect(desk.model.query == "42" && desk.editor("new")?.string == "file new")
      desk.menu.close(.editorPalette, choosing: "new")
      #expect(await desk.leaves(.editorPalette))
      #expect(desk.editor("new").map(desk.has) == true)
    }

    /// The person clicked in a pane before the file was drawn.
    @Test func aFileDrawnLateTakesTheKeyboardFromNobody() async throws {
      let desk = try await Desk()
      defer { desk.close() }
      await desk.openPalette(over: "a")
      desk.menu.close(.editorPalette, choosing: "new")
      #expect(await desk.leaves(.editorPalette))
      let composer = try desk.editComposer()
      desk.model.editors.append("new")
      #expect(await desk.until { desk.editor("new")?.window != nil })
      await desk.turn()
      #expect(desk.has(composer))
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
      desk.menu.close(.editorPalette, choosing: "a")
      #expect(await desk.leaves(.editorPalette))
      #expect(desk.editor("a").map(desk.has) == true)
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
        #expect(await desk.until { desk.menu.panesTakeKeys })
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
