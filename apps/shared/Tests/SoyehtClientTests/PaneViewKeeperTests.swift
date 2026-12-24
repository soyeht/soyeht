#if os(macOS)
  import AppKit
  import SwiftUI
  import Testing

  @testable import SoyehtClient

  /// What the Mac's code view does with the keeper (`EditorNativeViewport`), on a plain text.
  private struct KeptText: NSViewRepresentable {
    @MainActor final class Coordinator {
      let text = EditorKeyCommandTextView()
      let keeper: PaneViewKeeper?

      init(_ keeper: PaneViewKeeper?) {
        self.keeper = keeper
        text.string = "one\ntwo\nthree"
      }
    }

    /// Without one the text is made anew at every new place of the tree.
    let keeper: PaneViewKeeper?

    func makeCoordinator() -> Coordinator {
      keeper?.view(for: "pane-1") { Coordinator(keeper) } ?? Coordinator(nil)
    }
    func makeNSView(context: Context) -> EditorKeyCommandTextView { context.coordinator.text }
    func updateNSView(_ view: EditorKeyCommandTextView, context: Context) {}
    static func dismantleNSView(_ view: EditorKeyCommandTextView, coordinator: Coordinator) {
      coordinator.keeper?.left("pane-1")
    }
  }

  private struct AnyDrop: DropDelegate {
    func performDrop(info: DropInfo) -> Bool { true }
  }

  /// A pane as `PaneGrid` draws it: beside another one or the only one, where it takes the drop of
  /// another pane, and zoomed, where it takes none. The place of the only one is the same zoomed.
  private struct Stage: View {
    enum Drawing { case beside, only, zoomed, nowhere }
    let keeper: PaneViewKeeper?
    let drawing: Drawing

    var body: some View {
      switch drawing {
      case .beside:
        HStack {
          card
          Color.clear
        }
      case .only, .zoomed: card
      case .nowhere: Color.clear
      }
    }

    private var card: some View {
      KeptText(keeper: keeper)
        .dropTarget(of: [.data], delegate: drawing == .zoomed ? nil : AnyDrop())
    }
  }

  @MainActor private final class StageWindow {
    let keeper: PaneViewKeeper?
    let window: NSWindow
    private let host: NSHostingView<Stage>

    init(_ drawing: Stage.Drawing, keeper: PaneViewKeeper? = PaneViewKeeper()) {
      self.keeper = keeper
      _ = NSApplication.shared
      window = NSWindow(
        contentRect: NSRect(x: 0, y: 0, width: 400, height: 300), styleMask: [.titled],
        backing: .buffered, defer: false)
      window.isReleasedWhenClosed = false
      host = NSHostingView(rootView: Stage(keeper: keeper, drawing: drawing))
      window.contentView = host
      host.layoutSubtreeIfNeeded()
    }

    var text: EditorKeyCommandTextView? { Self.text(in: host) }

    private static func text(in view: NSView) -> EditorKeyCommandTextView? {
      if let text = view as? EditorKeyCommandTextView { return text }
      return view.subviews.lazy.compactMap { Self.text(in: $0) }.first
    }

    func draw(_ drawing: Stage.Drawing) async throws {
      host.rootView = Stage(keeper: keeper, drawing: drawing)
      host.layoutSubtreeIfNeeded()
      try await waitUntil { (self.text != nil) == (drawing != .nowhere) }
      // What waits for the end of the update, as the letting go of a view no place draws.
      for _ in 0..<5 { await Task.yield() }
    }

    func type(_ keys: String) throws {
      for key in keys {
        window.sendEvent(
          try #require(
            NSEvent.keyEvent(
              with: .keyDown, location: .zero, modifierFlags: [], timestamp: 0,
              windowNumber: window.windowNumber, context: nil, characters: String(key),
              charactersIgnoringModifiers: String(key), isARepeat: false, keyCode: 0)))
      }
    }
  }

  /// Redo with nothing to redo zooms the pane. The person goes on typing where the caret was.
  /// Nothing moves when the pane is the only one, so there its views stay without a keeper too:
  /// those of every kind of pane, not only the code view.
  @MainActor @Test(arguments: [true, false])
  func aPaneThatZoomsAndZoomsBackKeepsItsCaretAndTheKeyboard(only: Bool) async throws {
    let stage = StageWindow(only ? .only : .beside, keeper: only ? nil : PaneViewKeeper())
    defer { stage.window.close() }
    let text = try #require(stage.text)
    #expect(stage.window.makeFirstResponder(text))
    text.setSelectedRange(NSRange(location: 5, length: 0))

    try await stage.draw(.zoomed)
    #expect(stage.text === text)
    #expect(stage.window.firstResponder === text)
    #expect(text.selectedRange() == NSRange(location: 5, length: 0))
    try stage.type("k")

    try await stage.draw(only ? .only : .beside)
    #expect(stage.text === text)
    #expect(stage.window.firstResponder === text)
    try stage.type("kkkk")
    #expect(text.string == "one\ntkkkkkwo\nthree")
  }

  /// A pane that is drawn again takes no keyboard it did not have.
  @MainActor @Test func aPaneWithoutTheKeyboardTakesNoneWhenItZooms() async throws {
    let stage = StageWindow(.beside)
    defer { stage.window.close() }
    let text = try #require(stage.text)
    stage.window.makeFirstResponder(nil)
    try await stage.draw(.zoomed)
    #expect(stage.text === text)
    #expect(stage.window.firstResponder !== text)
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
      return KeptText.Coordinator(keeper)
    }
    #expect(made == 1)
  }
#endif
