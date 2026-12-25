#if os(macOS)
  import AppKit
  import SwiftTerm
  import SwiftUI
  import Testing

  @testable import SoyehtClient

  /// SwiftUI lends one text editor to the fields of every window of the process, so a test in
  /// another window takes it from a field in this one; the application has one window. Every test that
  /// types into a SwiftUI field takes it first and holds it to its end.
  @MainActor enum LentFieldEditor {
    private static var held = false

    static func take() async throws {
      while held { try await Task.sleep(for: .milliseconds(10)) }
      held = true
    }

    static func giveBack() { held = false }
  }

  /// Time that stands still: a wait ends when the test says so, or with its task.
  @MainActor final class StoppedClock {
    private var waits: [AsyncStream<Void>.Continuation] = []
    private(set) var ended = 0
    var begun: Int { waits.count }

    func wait() async {
      let (passing, wait) = AsyncStream.makeStream(of: Void.self)
      waits.append(wait)
      for await _ in passing {}
      ended += 1
    }

    /// The time of the wait that began as number `index` has passed.
    func pass(_ index: Int) { waits[index].finish() }

    func menu() -> PaneMenuAvailability { PaneMenuAvailability(wait: { _ in await self.wait() }) }
  }

  /// A window that is never shown; the test closes it.
  @MainActor func hiddenWindow(width: CGFloat, height: CGFloat) -> NSWindow {
    _ = NSApplication.shared
    let window = NSWindow(
      contentRect: NSRect(x: 0, y: 0, width: width, height: height), styleMask: [.titled],
      backing: .buffered, defer: false)
    window.isReleasedWhenClosed = false
    return window
  }

  /// Two panes that take keys in different ways, as SwiftUI and AppKit draw them, a button of a
  /// pane with a key of its own, and an overlay with a text field.
  @MainActor final class Desk {
    let window: NSWindow
    let clock: StoppedClock
    let menu: PaneMenuAvailability
    let view = UUID()
    let model = Model()
    let client = EngineClient(socket: "/tmp/sn-render-only/engine.sock")
    let findBar: EditorFindController

    /// The menu's command, which reaches the window as the application's does.
    static let showPalette = Notification.Name("desk-shows-the-palette")

    /// The find bar of an editor pane, as the application draws it.
    struct FindBar: View {
      let find: EditorFindController
      @FocusState private var focused: Bool

      var body: some View {
        TextField("Find", text: Binding(get: { find.query }, set: { find.setQuery($0) }))
          .focused($focused)
          .onAppear { focused = true }
          .onChange(of: find.fieldFocusRequest) { focused = true }
      }
    }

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

    /// The text of an editor pane, and the keys it got.
    final class EditorText: EditorKeyCommandTextView {
      var keys = 0
      var keepsKeyboard = false

      override func resignFirstResponder() -> Bool {
        keepsKeyboard ? false : super.resignFirstResponder()
      }

      override func keyDown(with event: NSEvent) {
        keys += 1
        // The application's text completes no word on Escape either.
        if event.keyCode != 53 { super.keyDown(with: event) }
      }
    }

    struct Editor: NSViewRepresentable {
      let paneId: String

      func makeNSView(context: Context) -> NSScrollView {
        let text = EditorText(frame: NSRect(x: 0, y: 0, width: 200, height: 40))
        text.string = "file \(paneId)"
        text.identifier = NSUserInterfaceItemIdentifier(paneId)
        let scroll = NSScrollView()
        scroll.documentView = text
        return scroll
      }

      func updateNSView(_ view: NSScrollView, context: Context) {
        guard let text = view.documentView as? EditorText else { return }
        text.keyboard.update(text, context.environment.paneKeyboard)
      }
    }

    struct Panes: View {
      @Bindable var model: Model
      let menu: PaneMenuAvailability
      let client: EngineClient
      let find: EditorFindController

      var body: some View {
        ScrollView {
          VStack {
            if menu.newPaneForm, !model.formLeft {
              TextField("Prompt", text: $model.prompt).newPaneOverlay(in: menu)
            }
            // As the application draws it: it takes keys once a test selects its pane in the client.
            MacTerminal(client: client, paneId: "pane-a", isShown: true).frame(height: 120)
              .paneKeyboard(of: "pane-a", in: client)
            if find.isPresented { FindBar(find: find) }
            ForEach(model.editors, id: \.self) { paneId in
              Editor(paneId: paneId).frame(height: 40).paneKeyboard(of: paneId, in: client)
            }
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
      let find: EditorFindController

      var body: some View {
        Panes(model: model, menu: menu, client: client, find: find)
          .frame(width: 800, height: 400)
          .environment(\.terminalKeyboardInputEnabled, menu.keyboardOverlay == nil)
          .windowOverlay(.needsYou, in: menu) { Overlay(model: model, focuses: true) }
          .windowOverlay(.editorPalette, in: menu) { Overlay(model: model, focuses: true) }
          .windowOverlay(.preferences, in: menu) { Overlay(model: model, focuses: false) }
          .overlaysTakeTheKeyboard(menu)
          .onReceive(NotificationCenter.default.publisher(for: Desk.showPalette)) { _ in
            menu.open(.editorPalette)
          }
          .onChange(of: model.formLeft) { _, left in if left { menu.close(.newPane) } }
      }
    }

    /// Nothing after the editor is held can throw, so the `close` of the test always gives it back.
    init() async throws {
      try await LentFieldEditor.take()
      let clock = StoppedClock()
      (self.clock, menu) = (clock, clock.menu())
      _ = NSApplication.shared
      PaneInteriorRendering.registerFonts()
      window = NSWindow(
        contentRect: NSRect(x: 0, y: 0, width: 800, height: 400),
        styleMask: [.titled, .resizable], backing: .buffered, defer: false)
      window.isReleasedWhenClosed = false
      menu.report(PaneWindowFacts(destination: .agents), by: view)
      findBar = EditorFindController(client: client, fileId: "a")
      window.contentView = NSHostingView(
        rootView: Room(model: model, menu: menu, client: client, find: findBar).environment(menu))
      #expect(await until { keyboard?.window != nil && terminal != nil && composer != nil })
    }

    func close() {
      client.requestStub = nil
      window.close()
      LentFieldEditor.giveBack()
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

    func editor(_ paneId: String) -> EditorText? {
      find(EditorText.self) { $0.identifier?.rawValue == paneId }
    }

    func select(_ paneId: String) {
      var facts = PaneWindowFacts(destination: .agents)
      facts.selectedPaneId = paneId
      menu.report(facts, by: view)
    }

    /// The person chooses a pane, or a place in it, in the editor palette, as the application does it.
    func choose(_ paneId: String) {
      client.select(paneId)
      menu.close(.editorPalette, choosing: paneId)
    }

    /// The editor palette over the pane `selected`, with the keyboard in its field.
    func openPalette(over selected: String) async {
      select(selected)
      menu.open(.editorPalette)
      #expect(await until { field("Search").map(has) == true })
    }

    /// The text of an editor pane, with the keyboard and its caret at `caret`.
    @discardableResult func edit(_ paneId: String, caret: Int? = nil) throws -> EditorText {
      let text = try #require(editor(paneId))
      window.makeFirstResponder(text)
      if let caret { text.setSelectedRange(NSRange(location: caret, length: 0)) }
      return text
    }

    /// The text of an editor pane, with the keyboard, and what watches the keys of the window. The
    /// window knows the pane as the selected one if it is `chosen`.
    func editWatched(
      _ paneId: String, chosen: Bool = false
    ) throws -> (EditorText, OverlayKeyboardView) {
      let text = try edit(paneId)
      if chosen { select(paneId) }
      return (text, try #require(keyboard))
    }

    /// The editor palette over a pane whose text had the keyboard.
    @discardableResult func openPaletteOverText(_ paneId: String) async throws -> EditorText {
      let text = try edit(paneId)
      await openPalette(over: paneId)
      return text
    }

    /// The composer, with the keyboard and its caret at `caret`.
    func editComposer(caret: Int? = nil) throws -> NSTextField {
      let composer = try #require(composer)
      window.makeFirstResponder(composer)
      if let caret {
        composer.currentEditor()?.selectedRange = NSRange(location: caret, length: 0)
      }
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
#endif
