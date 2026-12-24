#if os(macOS)
  import AppKit
  import SwiftTerm
  import SwiftUI
  import Testing

  @testable import SoyehtClient

  /// What a tab shows. Each case is also the pane's id.
  enum TabKind: String, CaseIterable, Sendable {
    case editor, writing, terminal, agent

    var paneId: String { self == .agent ? PaneInteriorFixture.paneId : rawValue }
  }

  /// Tabs as `PaneGrid.tabGroupSurface` draws them: those that are not shown stay in the window,
  /// but for an agent, which is drawn only while it is.
  private struct Tabs: View {
    let client: EngineClient
    let kinds: [TabKind]

    var body: some View {
      ZStack {
        ForEach(kinds, id: \.self) { kind in
          let shown = kind.paneId == client.selectedPaneId
          content(kind, shown: shown)
            .paneKeyboard(of: kind.paneId, in: client, shown: shown)
            .opacity(shown ? 1 : 0)
        }
      }
    }

    @ViewBuilder private func content(_ kind: TabKind, shown: Bool) -> some View {
      switch kind {
      case .editor, .writing:
        PaneText(paneId: kind.paneId, keeper: nil, writing: kind == .writing)
      case .terminal: MacTerminal(client: client, paneId: kind.paneId)
      case .agent:
        if shown {
          AgentConversationView(client: client, paneId: kind.paneId)
        }
      }
    }
  }

  @MainActor private final class TabWindow {
    let client = PaneInteriorFixture.client()
    let window: NSWindow
    private let kinds: [TabKind]
    private let host: NSHostingView<Tabs>

    /// The first of `kinds` is shown.
    init(_ kinds: TabKind...) {
      PaneInteriorRendering.registerFonts()
      _ = NSApplication.shared
      self.kinds = kinds
      client.selectedPaneId = kinds[0].paneId
      window = NSWindow(
        contentRect: NSRect(x: 0, y: 0, width: 600, height: 500), styleMask: [.titled],
        backing: .buffered, defer: false)
      window.isReleasedWhenClosed = false
      host = NSHostingView(rootView: Tabs(client: client, kinds: kinds))
      window.contentView = host
      host.layoutSubtreeIfNeeded()
    }

    private func first<Found: NSView>(
      _: Found.Type, in view: NSView, where fits: (Found) -> Bool = { _ in true }
    ) -> Found? {
      if let found = view as? Found, fits(found) { return found }
      for child in view.subviews {
        if let found = first(Found.self, in: child, where: fits) { return found }
      }
      return nil
    }

    func text(_ kind: TabKind) -> HostFileTextView? {
      first(HostFileTextView.self, in: host) { $0.identifier?.rawValue == kind.paneId }
    }

    var terminal: TerminalSurface? { first(TerminalSurface.self, in: host) }

    /// The field of the agent's composer.
    var composer: NSView? {
      first(NSView.self, in: host) {
        ($0 as? NSTextField)?.isEditable == true
          || (($0 as? NSTextView)?.isEditable == true && !($0 is HostFileTextView))
      }
    }

    func hasKeyboard(_ kind: TabKind) -> Bool {
      switch kind {
      case .editor, .writing: window.firstResponder === text(kind)
      case .terminal: terminal != nil && window.firstResponder === terminal
      case .agent: false
      }
    }

    /// Waits until the tabs are drawn as they are selected.
    func drawn() async throws {
      host.layoutSubtreeIfNeeded()
      try await waitUntil {
        self.kinds.filter { $0 != .agent }.allSatisfy { kind in
          let keyboard =
            kind == .terminal ? self.terminal?.keyboard : self.text(kind)?.keyboard
          return keyboard?.state.shown == (kind.paneId == self.client.selectedPaneId)
        }
      }
      for _ in 0..<5 { await Task.yield() }
    }
  }

  /// A pane key, or a click on a tab, shows the other tab. The keys that follow go to it, also one
  /// that comes before it is drawn, and none to the text that is behind it now: it would be saved.
  @MainActor
  @Test(
    arguments: [
      (TabKind.writing, TabKind.editor), (.editor, .writing), (.terminal, .editor),
      (.terminal, .writing), (.editor, .terminal), (.writing, .terminal),
    ])
  func aTabTakesTheKeysInTheStepThatShowsIt(from front: TabKind, to other: TabKind) async throws {
    let tabs = TabWindow(front, other)
    defer { tabs.window.close() }
    try await tabs.drawn()
    #expect(tabs.hasKeyboard(front))
    let before = tabs.text(front)?.string

    tabs.client.select(other.paneId)
    #expect(tabs.hasKeyboard(other))
    try tabs.window.type("k")
    try await tabs.drawn()
    #expect(tabs.hasKeyboard(other))
    try tabs.window.type("x")
    #expect(tabs.text(front)?.string == before)
    if let text = tabs.text(other) { #expect(text.string.contains("kx")) }

    tabs.client.select(front.paneId)
    #expect(tabs.hasKeyboard(front))
    try await tabs.drawn()
    try tabs.window.type("y")
    if let text = tabs.text(front) { #expect(text.string.contains("y")) }
    #expect(tabs.text(other)?.string.contains("y") != true)
  }

  /// The composer of an agent, which is not drawn behind a tab.
  @MainActor @Test(arguments: [TabKind.editor, .writing])
  func aTabInPlaceOfAnAgentTakesTheKeys(_ other: TabKind) async throws {
    let tabs = TabWindow(.agent, other)
    defer { tabs.window.close() }
    try await tabs.drawn()
    let agent = TabKind.agent.paneId
    #expect(tabs.window.makeFirstResponder(try #require(tabs.composer)))
    try tabs.window.type("a")
    #expect(tabs.client.drafts.text(for: agent) == "a")

    tabs.client.select(other.paneId)
    try await tabs.drawn()
    #expect(tabs.hasKeyboard(other))
    try tabs.window.type("x")
    #expect(tabs.text(other)?.string.contains("x") == true)
    #expect(tabs.client.drafts.text(for: agent) == "a")

    tabs.client.select(agent)
    try await tabs.drawn()
    try tabs.window.type("y")
    #expect(tabs.text(other)?.string.contains("y") == false)
  }

  /// The last guard, should the keyboard stay in a text behind another tab all the same.
  @MainActor @Test(arguments: [TabKind.editor, .writing])
  func aTextBehindAnotherTabRefusesTheKey(_ hidden: TabKind) async throws {
    let tabs = TabWindow(.terminal, hidden)
    defer { tabs.window.close() }
    try await tabs.drawn()
    let text = try #require(tabs.text(hidden))
    let before = text.string
    #expect(!text.acceptsFirstResponder)
    text.keyDown(with: try tabs.window.press("k"))
    tabs.window.makeFirstResponder(text)
    try tabs.window.type("k")
    #expect(text.string == before)
  }

  /// A text whose pane is not selected keeps the keyboard a click gave it, until a tab covers it.
  @MainActor @Test func aTextThatGoesBehindATabGivesTheKeyboardUp() async throws {
    let tabs = TabWindow(.writing, .editor)
    defer { tabs.window.close() }
    try await tabs.drawn()
    let text = try #require(tabs.text(.writing))
    text.keyboard.update(text, PaneKeyboard.State())
    #expect(tabs.window.makeFirstResponder(text))
    text.keyboard.update(text, PaneKeyboard.State(allowed: false))
    #expect(tabs.window.firstResponder === text)
    text.keyboard.update(text, PaneKeyboard.State(shown: false))
    #expect(tabs.window.firstResponder !== text)
  }
#endif
