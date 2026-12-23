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
    let model = Model()

    @Observable final class Model {
      var composer = "draft"
      var query = ""
      var arrows = 0
      var paneButton = 0
      var overlayButton = 0
      var returns = 0
      var prompt = ""
    }

    struct Panes: View {
      @Bindable var model: Model
      let menu: PaneMenuAvailability
      let client: EngineClient

      var body: some View {
        ScrollView {
          VStack {
            if menu.newPaneForm {
              TextField("Prompt", text: $model.prompt).newPaneOverlay(in: menu)
            }
            MacTerminal(client: client, paneId: "pane-a").frame(height: 120)
            TextField("Composer", text: $model.composer)
            Button("Send") { model.paneButton += 1 }
              .keyboardShortcut(.return, modifiers: .command)
          }
        }
        .clipShape(RoundedRectangle(cornerRadius: 8)).shadow(radius: 4)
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
        .clipShape(RoundedRectangle(cornerRadius: 8)).shadow(radius: 4)
        .overlayReturn { model.returns += 1 }
        .task {
          await Task.yield()
          if focuses { focused = true }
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
          .windowOverlay(.preferences, in: menu) { Overlay(model: model, focuses: false) }
          .overlaysTakeTheKeyboard(menu)
      }
    }

    init() async throws {
      try await LentFieldEditor.free()
      LentFieldEditor.held = true
      _ = NSApplication.shared
      PaneInteriorRendering.registerFonts()
      window = NSWindow(
        contentRect: NSRect(x: 0, y: 0, width: 800, height: 400),
        styleMask: [.titled, .resizable], backing: .buffered, defer: false)
      window.isReleasedWhenClosed = false
      menu.report(PaneWindowFacts(destination: .agents), by: UUID())
      let client = EngineClient(socket: "/tmp/sn-render-only/engine.sock")
      window.contentView = NSHostingView(
        rootView: Room(model: model, menu: menu, client: client).environment(menu))
      try await settle()
    }

    func close() {
      window.close()
      LentFieldEditor.held = false
    }

    func settle(_ time: Duration = .milliseconds(120)) async throws {
      window.contentView?.layoutSubtreeIfNeeded()
      try await Task.sleep(for: time)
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
      let event = try #require(
        NSEvent.keyEvent(
          with: .keyDown, location: .zero, modifierFlags: flags, timestamp: 0,
          windowNumber: window.windowNumber, context: nil, characters: characters,
          charactersIgnoringModifiers: characters, isARepeat: false, keyCode: code))
      guard let left = try #require(keyboard).filter(event) else { return }
      if flags.contains(.command), window.performKeyEquivalent(with: left) { return }
      window.sendEvent(left)
    }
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
        try await desk.settle()
        for key in ["z", " "] { try desk.press(key) }
        let returns = desk.model.returns
        try desk.press("\r", code: enter)
        #expect(desk.model.returns == returns + 1, "\(pane): Return is the overlay's")
        desk.window.firstResponder?.tryToPerform(#selector(NSText.paste(_:)), with: nil)
        #expect(desk.model.composer == "draft", "\(pane)")
        #expect(desk.window.firstResponder === desk.keyboard, "\(pane)")

        try desk.press("\u{1b}", code: escape)
        #expect(desk.menu.overlay == nil, "\(pane): Escape closes it")
        try await desk.settle()
        #expect(desk.has(holder), "\(pane): the keyboard is back")
      }
    }

    @Test func aFieldOfTheOverlayTakesTheKeysAndThePaneGetsItsOwnBack() async throws {
      let desk = try await Desk()
      defer { desk.close() }
      let composer = try #require(desk.composer)
      desk.window.makeFirstResponder(composer)
      composer.currentEditor()?.selectedRange = NSRange(location: 2, length: 0)
      desk.menu.open(.needsYou)
      try await desk.settle()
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
      try await desk.settle()
      #expect(desk.has(composer))
      try desk.press("X")
      #expect(desk.model.composer == "drXaft", "the caret is where it was")
    }

    /// SwiftUI gives the overlay's field the keyboard a moment after it is asked to.
    @Test func anOverlayClosedAsItsFieldAsksForTheKeyboardStillGivesItBack() async throws {
      let desk = try await Desk()
      defer { desk.close() }
      let composer = try #require(desk.composer)
      desk.window.makeFirstResponder(composer)
      desk.menu.open(.needsYou)
      try await desk.settle(.milliseconds(1))
      desk.menu.close(.needsYou)
      try await desk.settle()
      #expect(desk.has(composer))
    }

    @Test func aPaneThatTakesTheKeyboardUnderAnOverlayLosesItWithoutAKey() async throws {
      let desk = try await Desk()
      defer { desk.close() }
      desk.menu.open(.preferences)
      try await desk.settle()
      desk.window.makeFirstResponder(desk.composer)
      try await desk.settle()
      #expect(desk.window.firstResponder === desk.keyboard)
      try desk.press("\t", code: tab)
      #expect(!desk.has(try #require(desk.composer)), "Tab does not walk into a pane")
      try desk.press("q")
      #expect(desk.model.query == "q", "it goes to the overlay's field")
    }

    @Test func aCommandKeyGoesToTheOverlayAndNotToAButtonBehindIt() async throws {
      let desk = try await Desk()
      defer { desk.close() }
      try desk.press("\r", code: enter, .command)
      #expect(desk.model.paneButton == 1, "with no overlay up")
      desk.menu.open(.preferences)
      try await desk.settle()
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
      try await desk.settle()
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
