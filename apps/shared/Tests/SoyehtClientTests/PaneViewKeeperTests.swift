#if os(macOS)
  import AppKit
  import SwiftUI
  import Testing

  @testable import SoyehtClient

  /// What the Mac's code view does with the keeper and the keyboard (`EditorNativeViewport`), and
  /// its writing panes with the keyboard alone (`takeKeyboard`), on a plain text.
  struct PaneText: NSViewRepresentable {
    @MainActor final class Coordinator {
      let text: HostFileTextView
      let paneId: String
      let keeper: PaneViewKeeper?

      init(_ paneId: String, _ keeper: PaneViewKeeper?, writing: Bool = false) {
        text = writing ? HostFileTextView() : EditorKeyCommandTextView()
        self.paneId = paneId
        self.keeper = keeper
        text.string = "one\ntwo\nthree"
        text.identifier = NSUserInterfaceItemIdentifier(paneId)
      }
    }

    let paneId: String
    /// Without one the text is made anew at every new place of the tree.
    let keeper: PaneViewKeeper?
    let writing: Bool

    func makeCoordinator() -> Coordinator {
      guard let keeper else { return Coordinator(paneId, nil, writing: writing) }
      return keeper.view(for: paneId) { Coordinator(paneId, keeper) }
    }
    func makeNSView(context: Context) -> HostFileTextView {
      let text = context.coordinator.text
      text.keyboard.drawnAnew()
      return text
    }
    func updateNSView(_ view: HostFileTextView, context: Context) {
      view.keyboard.update(view, context.environment.paneKeyboard)
    }
    static func dismantleNSView(_ view: HostFileTextView, coordinator: Coordinator) {
      coordinator.keeper?.left(coordinator.paneId)
    }
  }

  private struct AnyDrop: DropDelegate {
    func performDrop(info: DropInfo) -> Bool { true }
  }

  /// A pane as `PaneGrid` draws it: beside another one or the only one, where it takes the drop of
  /// another pane, and zoomed, where it takes none. The place of the only one is the same zoomed.
  /// In tabs the panes that are not selected stay in the window.
  private struct Stage: View {
    enum Drawing { case beside, only, zoomed, tabs, nowhere }
    let client: EngineClient
    let keeper: PaneViewKeeper?
    let writing: Bool
    var drawing: Drawing
    var covered = false

    var body: some View {
      panes.environment(\.terminalKeyboardInputEnabled, !covered)
    }

    @ViewBuilder private var panes: some View {
      switch drawing {
      case .beside:
        HStack {
          card("pane-1")
          Color.clear
        }
      case .only, .zoomed: card("pane-1")
      case .tabs:
        ZStack {
          ForEach(["pane-1", "pane-2"], id: \.self) { paneId in
            card(paneId).opacity(paneId == client.selectedPaneId ? 1 : 0)
          }
        }
      case .nowhere: Color.clear
      }
    }

    private func card(_ paneId: String) -> some View {
      PaneText(paneId: paneId, keeper: keeper, writing: writing)
        .paneKeyboard(of: paneId, in: client)
        .dropTarget(of: [.data], delegate: drawing == .zoomed ? nil : AnyDrop())
    }
  }

  @MainActor private final class StageWindow {
    let client = EngineClient(socket: "/tmp/sn-render-only/engine.sock")
    let keeper: PaneViewKeeper?
    let window: NSWindow
    /// Stands for the field of an overlay, or of the find bar.
    let field = NSTextField(frame: NSRect(x: 20, y: 20, width: 200, height: 30))
    private let host: NSHostingView<Stage>

    init(
      _ drawing: Stage.Drawing, selected: String? = "pane-1",
      keeper: PaneViewKeeper? = PaneViewKeeper(), writing: Bool = false
    ) {
      client.selectedPaneId = selected
      self.keeper = keeper
      _ = NSApplication.shared
      window = NSWindow(
        contentRect: NSRect(x: 0, y: 0, width: 400, height: 300), styleMask: [.titled],
        backing: .buffered, defer: false)
      window.isReleasedWhenClosed = false
      host = NSHostingView(
        rootView: Stage(client: client, keeper: keeper, writing: writing, drawing: drawing))
      window.contentView = host
      host.addSubview(field)
      host.layoutSubtreeIfNeeded()
    }

    func text(_ paneId: String = "pane-1") -> HostFileTextView? {
      Self.text(paneId, in: host)
    }

    private static func text(_ paneId: String, in view: NSView) -> HostFileTextView? {
      if let text = view as? HostFileTextView, text.identifier?.rawValue == paneId {
        return text
      }
      return view.subviews.lazy.compactMap { Self.text(paneId, in: $0) }.first
    }

    /// Draws the stage as after a click or a key somewhere else than in the text.
    func draw(
      _ drawing: Stage.Drawing, selected: String? = "pane-1", covered: Bool = false
    ) async throws {
      client.selectedPaneId = selected
      host.rootView.drawing = drawing
      host.rootView.covered = covered
      host.layoutSubtreeIfNeeded()
      try await waitUntil {
        guard drawing != .nowhere else { return self.text() == nil }
        return (drawing == .tabs ? ["pane-1", "pane-2"] : ["pane-1"]).allSatisfy {
          guard let state = self.text($0)?.keyboard.state else { return false }
          return state.selected == ($0 == selected) && state.allowed == !covered
        }
      }
      // What waits for the end of the update, as the letting go of a view no place draws.
      for _ in 0..<5 { await Task.yield() }
    }

    func type(_ keys: String) throws { try window.type(keys) }
  }

  extension NSWindow {
    func press(_ key: Character) throws -> NSEvent {
      try #require(
        NSEvent.keyEvent(
          with: .keyDown, location: .zero, modifierFlags: [], timestamp: 0,
          windowNumber: windowNumber, context: nil, characters: String(key),
          charactersIgnoringModifiers: String(key), isARepeat: false, keyCode: 0))
    }

    /// With the keyboard nowhere a key would only make AppKit beep.
    func type(_ keys: String) throws {
      for key in keys where firstResponder !== self { sendEvent(try press(key)) }
    }
  }

  /// Redo with nothing to redo zooms the pane. The person goes on typing where the caret was.
  /// Nothing moves when the pane is the only one, so there its views stay without a keeper too:
  /// those of every kind of pane, not only the code view.
  @MainActor @Test(arguments: [true, false])
  func aPaneThatZoomsAndZoomsBackKeepsItsCaretAndTheKeyboard(only: Bool) async throws {
    let stage = StageWindow(only ? .only : .beside, keeper: only ? nil : PaneViewKeeper())
    defer { stage.window.close() }
    let text = try #require(stage.text())
    text.setSelectedRange(NSRange(location: 5, length: 0))

    try await stage.draw(.zoomed)
    #expect(stage.text() === text)
    #expect(stage.window.firstResponder === text)
    #expect(text.selectedRange() == NSRange(location: 5, length: 0))
    try stage.type("k")

    try await stage.draw(only ? .only : .beside)
    #expect(stage.text() === text)
    #expect(stage.window.firstResponder === text)
    try stage.type("kkkk")
    #expect(text.string == "one\ntkkkkkwo\nthree")
  }

  /// The person comes back to a workspace whose selected pane is an editor, or a writing pane,
  /// whose three kinds have this text and no keeper, and types.
  @MainActor @Test(arguments: [false, true])
  func theTextOfTheSelectedPaneTakesTheKeysWhenItIsDrawn(writing: Bool) async throws {
    let stage = StageWindow(.beside, keeper: writing ? nil : PaneViewKeeper(), writing: writing)
    defer { stage.window.close() }
    try await stage.draw(.nowhere)
    try await stage.draw(.beside)
    let text = try #require(stage.text())
    #expect(stage.window.firstResponder === text)
    try stage.type("k")
    #expect(text.string.contains("k"))

    // One that is not selected is only drawn.
    try await stage.draw(.nowhere)
    try await stage.draw(.beside, selected: "pane-2")
    #expect(stage.window.firstResponder !== stage.text())
  }

  /// The person went to a field outside the panes before the text of the selected one was drawn, as
  /// a file that is still being opened. The field keeps their keys, unless it goes as the text comes.
  @MainActor @Test(arguments: [false, true])
  func aTextDrawnLateTakesTheKeysFromNoFieldThatStays(goes: Bool) async throws {
    let stage = StageWindow(.beside)
    defer { stage.window.close() }
    try await stage.draw(.nowhere)
    #expect(stage.window.makeFirstResponder(stage.field))
    try stage.type("a")
    if goes { DispatchQueue.main.async { stage.field.removeFromSuperview() } }
    try await stage.draw(.beside)
    await withCheckedContinuation { done in DispatchQueue.main.async { done.resume() } }
    try stage.type("k")
    let text = try #require(stage.text())
    #expect(text.string.contains("k") == goes)
    if !goes { #expect(stage.field.currentEditor()?.string == "ak") }
  }

  /// As a composer gives the keyboard up SwiftUI can draw the panes: the view of the one that is
  /// being selected has taken the keyboard then, and loses it with the composer's.
  @MainActor @Test func aViewThatLostTheKeyboardAsItsPaneIsSelectedTakesItAgain() {
    let window = hiddenWindow(width: 100, height: 100)
    defer { window.close() }
    let text = HostFileTextView(usingTextLayoutManager: false)
    window.contentView?.addSubview(text)
    let keyboards = PaneKeyboards()
    text.keyboard.update(
      text, PaneKeyboard.State(selected: true, paneId: "a", keyboards: keyboards))
    #expect(window.firstResponder === text)
    window.makeFirstResponder(nil)
    keyboards.select("a")
    #expect(window.firstResponder === text)
  }

  /// The key that goes to the next tab, or pane, takes the keyboard along.
  @MainActor @Test(arguments: [false, true])
  func theTextOfAPaneTakesTheKeysWhenThePaneIsSelected(writing: Bool) async throws {
    let stage = StageWindow(.tabs, keeper: writing ? nil : PaneViewKeeper(), writing: writing)
    defer { stage.window.close() }
    let first = try #require(stage.text())
    let second = try #require(stage.text("pane-2"))
    #expect(stage.window.firstResponder === first)

    try await stage.draw(.tabs, selected: "pane-2")
    try stage.type("k")
    #expect(second.string.contains("k"))
    try await stage.draw(.tabs, selected: "pane-1")
    try stage.type("x")
    #expect(first.string.contains("x"))
    #expect(!first.string.contains("k") && !second.string.contains("x"))

    // A pane that is no longer selected gets no key.
    try await stage.draw(.tabs, selected: "pane-3")
    #expect(!(stage.window.firstResponder is NSTextView))
  }

  /// A palette or Preferences is open over the panes.
  @MainActor @Test func aTextUnderAnOverlayTakesTheKeysOnlyOnceItCloses() async throws {
    let stage = StageWindow(.nowhere)
    defer { stage.window.close() }
    try await stage.draw(.nowhere, covered: true)
    #expect(stage.window.makeFirstResponder(stage.field))
    // Its pane is drawn, and another one is selected.
    try await stage.draw(.tabs, covered: true)
    try stage.type("a")
    try await stage.draw(.tabs, selected: "pane-2", covered: true)
    try stage.type("b")
    #expect(stage.field.currentEditor()?.string == "ab")

    try await stage.draw(.tabs, selected: "pane-2")
    try stage.type("k")
    #expect(stage.text("pane-2")?.string.contains("k") == true)
    #expect(stage.text()?.string == "one\ntwo\nthree")
  }

  /// The keyboard goes back to where it was when an overlay closes: to the text, though the field
  /// of the overlay may still be there, and not to it when the find field had it.
  @MainActor @Test(arguments: [true, false])
  func anOverlayGivesTheKeyboardBackToWhatHadIt(textHadIt: Bool) async throws {
    let stage = StageWindow(.only)
    defer { stage.window.close() }
    let text = try #require(stage.text())
    if !textHadIt { #expect(stage.window.makeFirstResponder(stage.field)) }
    try await stage.draw(.only, covered: true)
    #expect(stage.window.makeFirstResponder(stage.field))
    try await stage.draw(.only)
    try stage.type("k")
    #expect(text.string.contains("k") == textHadIt)
    #expect((stage.field.currentEditor()?.string == "k") == !textHadIt)
  }

  /// A click in the find bar of a pane that was not selected selects it too.
  @MainActor @Test(arguments: [true, false])
  func aClickInAFieldOfAPaneLeavesTheKeyboardThere(inField: Bool) async throws {
    let stage = StageWindow(.only, selected: nil)
    defer { stage.window.close() }
    let text = try #require(stage.text())
    #expect(stage.window.makeFirstResponder(stage.field))
    let place = inField ? NSPoint(x: stage.field.bounds.midX, y: stage.field.bounds.midY) : nil
    let click = try #require(
      NSEvent.mouseEvent(
        with: .leftMouseDown,
        location: place.map { stage.field.convert($0, to: nil) } ?? NSPoint(x: 390, y: 150),
        modifierFlags: [], timestamp: 0, windowNumber: stage.window.windowNumber, context: nil,
        eventNumber: 1, clickCount: 1, pressure: 1))
    text.keyboard.lastEvent = { click }
    try await stage.draw(.only)
    try stage.type("k")
    #expect(text.string.contains("k") == !inField)
  }

  /// The panes of a workspace that is not on screen are not held.
  @MainActor @Test func aPaneNoPlaceDrawsIsLetGo() async throws {
    let stage = StageWindow(.beside)
    defer { stage.window.close() }
    try await stage.draw(.zoomed)
    try await stage.draw(.nowhere)
    let keeper = try #require(stage.keeper)
    var made = 0
    _ = keeper.view(for: "pane-1") {
      made += 1
      return PaneText.Coordinator("pane-1", keeper)
    }
    #expect(made == 1)
  }
#endif
