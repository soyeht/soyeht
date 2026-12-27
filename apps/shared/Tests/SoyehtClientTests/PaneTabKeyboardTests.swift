#if os(macOS)
  import AppKit
  import SoyehtProtocol
  import SwiftTerm
  import SwiftUI
  import Testing

  @testable import SoyehtClient

  /// What a tab shows. Each case is also the pane's id.
  enum TabKind: String, CaseIterable, Sendable {
    case editor, writing, terminal, agent, secondAgent

    var paneId: String { self == .agent ? PaneInteriorFixture.paneId : rawValue }
    var isAgent: Bool { self == .agent || self == .secondAgent }
  }

  /// Tabs as `PaneGrid.tabGroupSurface` draws them: those that are not shown stay in the window,
  /// but for an agent, which is drawn only while it is.
  private struct Tabs: View {
    let client: EngineClient
    let kinds: [TabKind]
    /// Panes beside each other, which are all shown.
    var beside = false
    var covered = false

    var body: some View {
      ZStack {
        ForEach(kinds, id: \.self) { kind in
          let shown = beside || kind.paneId == client.selectedPaneId
          content(kind, shown: shown)
            .paneKeyboard(of: kind.paneId, in: client, shown: shown)
            .opacity(shown ? 1 : 0)
        }
      }
      .environment(\.terminalKeyboardInputEnabled, !covered)
    }

    @ViewBuilder private func content(_ kind: TabKind, shown: Bool) -> some View {
      switch kind {
      case .editor, .writing:
        PaneText(paneId: kind.paneId, keeper: nil, writing: kind == .writing)
      case .terminal: MacTerminal(client: client, paneId: kind.paneId, isShown: shown)
      case .agent, .secondAgent:
        if shown {
          AgentConversationView(client: client, paneId: kind.paneId)
        }
      }
    }
  }

  @MainActor private final class TabWindow {
    let client = PaneInteriorFixture.client()
    let window: NSWindow
    /// Stands for the field of an overlay.
    let field = NSTextField(frame: NSRect(x: 20, y: 20, width: 200, height: 30))
    private let kinds: [TabKind]
    private let beside: Bool
    private let host: NSHostingView<Tabs>
    private var holdsEditor = false

    /// The first of `kinds` is shown.
    init(_ kinds: [TabKind], beside: Bool = false) {
      PaneInteriorRendering.registerFonts()
      _ = NSApplication.shared
      self.kinds = kinds
      self.beside = beside
      client.selectedPaneId = kinds[0].paneId
      // The composer the app opens with takes the keyboard, once in a process: which test that
      // is would depend on their order.
      _ = InitialComposerFocus.shared.claim(selectedAndShown: true)
      // The shared ones hold the text and the caret of each pane by its id, and another test, or
      // another case of this one, draws this pane at the same time.
      client.drafts = AgentPromptDrafts()
      window = hiddenWindow(width: 600, height: 500)
      host = NSHostingView(rootView: Tabs(client: client, kinds: kinds, beside: beside))
      window.contentView = host
      host.addSubview(field)
      host.layoutSubtreeIfNeeded()
    }

    /// The window with its tabs drawn; the test closes it.
    static func open(_ kinds: TabKind..., beside: Bool = false) async throws -> TabWindow {
      let tabs = TabWindow(kinds, beside: beside)
      try await tabs.orClose { try await tabs.drawn() }
      return tabs
    }

    /// The same with the draft "ac" typed in the agent's composer, which has the keyboard with its
    /// cursor at `caret`. `other` is beside it, or its tab.
    static func composing(
      from other: TabKind, beside: Bool = true, caret: Int = 1
    ) async throws -> TabWindow {
      let tabs = try await open(other, .agent, beside: beside)
      try await tabs.orClose { try await tabs.compose("ac", caret: caret) }
      return tabs
    }

    private func orClose(_ step: @MainActor () async throws -> Void) async throws {
      do { try await step() } catch {
        close()
        throw error
      }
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
        guard $0 !== field else { return false }
        return ($0 as? NSTextField)?.isEditable == true
          || (($0 as? NSTextView)?.isEditable == true && !($0 is HostFileTextView))
      }
    }

    /// The text of the composer while it has the keyboard.
    var composing: NSTextView? {
      window.firstResponder.flatMap { $0 is HostFileTextView ? nil : $0 as? NSTextView }
        .flatMap { $0.delegate === field ? nil : $0 }
    }

    /// What has the keyboard, for a test that fails: AppKit gives a view it, and SwiftUI knows of it
    /// only when it gave it itself.
    var holder: Testing.Comment {
      "The keyboard is with \(window.firstResponder.map { "\(type(of: $0))" } ?? "none")"
    }

    func wait(
      until condition: @MainActor () -> Bool, sourceLocation: SourceLocation = #_sourceLocation
    ) async {
      let done = await settle(until: condition)
      #expect(done, holder, sourceLocation: sourceLocation)
    }

    /// The person comes to the agent, whose composer had the keyboard the last time, types a draft
    /// and puts the cursor at `caret`. The app gives the composer the keyboard: a window that is
    /// never shown does not tell SwiftUI of a field that AppKit made the first responder. It is
    /// noted again before they can go to another pane; asking takes the note, so it is put back.
    func compose(_ draft: String, caret: Int) async throws {
      let (drafts, agent) = (client.drafts, TabKind.agent.paneId)
      try #require(client.selectedPaneId != agent && !holdsEditor)
      try await LentFieldEditor.take()
      holdsEditor = true
      drafts.keepFocus(true, for: agent, selected: true)
      client.select(agent)
      try await drawn()
      await wait { self.composing != nil && drafts.takeFocus(for: agent) }
      drafts.keepFocus(true, for: agent, selected: true)
      try window.type(draft)
      try #require(composing).setSelectedRange(NSRange(location: caret, length: 0))
      await wait {
        drafts.text(for: agent) == draft && drafts.caret(for: agent).offset(in: draft) == caret
      }
      // A person does not leave in the step of the last key. What SwiftUI still has to draw then hides
      // what it does as a composer it is done with gives the keyboard up.
      await turns(3)
    }

    func select(_ kind: TabKind) { client.select(kind.paneId) }

    /// What the agent is to be sent.
    var draft: String { client.drafts.text(for: TabKind.agent.paneId) }

    /// The person goes from the composer to `kind`, which has the keyboard in the same step.
    func leave(for kind: TabKind, sourceLocation: SourceLocation = #_sourceLocation) {
      select(kind)
      #expect(hasKeyboard(kind), holder, sourceLocation: sourceLocation)
    }

    /// The composer has the keyboard, with its cursor after the first letter.
    func composerIsBack(sourceLocation: SourceLocation = #_sourceLocation) async {
      await wait(
        until: { self.composing?.selectedRange() == NSRange(location: 1, length: 0) },
        sourceLocation: sourceLocation)
    }

    /// The next key goes in the draft "ac" where its cursor was.
    func typesInTheDraft(sourceLocation: SourceLocation = #_sourceLocation) async throws {
      await composerIsBack(sourceLocation: sourceLocation)
      try window.type("b")
      #expect(draft == "abc", holder, sourceLocation: sourceLocation)
    }

    /// Longer than a composer waits for the keyboard it asked for, and says what became of it.
    func rest() async throws { try await Task.sleep(for: .milliseconds(700)) }

    /// Turns of the main queue.
    func turns(_ count: Int) async {
      for _ in 0..<count {
        await withCheckedContinuation { turn in DispatchQueue.main.async { turn.resume() } }
      }
    }

    func hasKeyboard(_ kind: TabKind) -> Bool {
      switch kind {
      case .editor, .writing: window.firstResponder === text(kind)
      case .terminal: terminal != nil && window.firstResponder === terminal
      case .agent, .secondAgent: false
      }
    }

    func close() {
      window.close()
      if holdsEditor { LentFieldEditor.giveBack() }
      holdsEditor = false
    }

    func layOut() { host.layoutSubtreeIfNeeded() }

    /// What holds the keyboard of the application's window. The caller takes it out again.
    func holding() -> OverlayKeyboardView {
      let view = OverlayKeyboardView(rule: StoppedClock().menu())
      host.addSubview(view)
      return view
    }

    /// Waits until the tabs are drawn as they are selected.
    func drawn(covered: Bool = false) async throws {
      host.rootView.covered = covered
      host.layoutSubtreeIfNeeded()
      try await waitUntil {
        self.kinds.filter { !$0.isAgent }.allSatisfy { kind in
          let keyboard =
            kind == .terminal ? self.terminal?.keyboard : self.text(kind)?.keyboard
          guard let state = keyboard?.state else { return false }
          let selected = kind.paneId == self.client.selectedPaneId
          return state.selected == selected && state.shown == (selected || self.beside)
            && state.allowed == !covered
        }
      }
      for _ in 0..<5 { await Task.yield() }
    }
  }

  /// A pane key, or a click on a tab, shows the other tab or goes to the pane beside. The keys that
  /// follow go to it, also one that comes before it is drawn, and none to the pane left: a text
  /// would be saved, a terminal could run them.
  @MainActor
  @Test(
    arguments: [
      (TabKind.writing, TabKind.editor), (.editor, .writing), (.terminal, .editor),
      (.terminal, .writing), (.editor, .terminal), (.writing, .terminal),
    ], [false, true])
  func aTabTakesTheKeysInTheStepThatShowsIt(_ move: (TabKind, TabKind), beside: Bool)
    async throws
  {
    let (front, other) = move
    let tabs = try await TabWindow.open(front, other, beside: beside)
    defer { tabs.close() }
    #expect(tabs.hasKeyboard(front))
    let before = tabs.text(front)?.string

    tabs.select(other)
    #expect(tabs.hasKeyboard(other))
    #expect(tabs.terminal?.takesKeys != (front == .terminal))
    try tabs.window.type("k")
    try await tabs.drawn()
    #expect(tabs.hasKeyboard(other))
    try tabs.window.type("x")
    #expect(tabs.text(front)?.string == before)
    if let text = tabs.text(other) { #expect(text.string.contains("kx")) }

    tabs.select(front)
    #expect(tabs.hasKeyboard(front))
    try await tabs.drawn()
    try tabs.window.type("y")
    if let text = tabs.text(front) { #expect(text.string.contains("y")) }
    #expect(tabs.text(other)?.string.contains("y") != true)
  }

  /// The composer of an agent, which is not drawn behind a tab.
  @MainActor @Test(arguments: [TabKind.editor, .writing])
  func aTabInPlaceOfAnAgentTakesTheKeys(_ other: TabKind) async throws {
    let tabs = try await TabWindow.open(other, .agent)
    defer { tabs.close() }
    let agent = TabKind.agent.paneId
    try await tabs.compose("a", caret: 1)

    tabs.leave(for: other)
    try tabs.window.type("k")
    try await tabs.drawn()
    try tabs.window.type("x")
    #expect(tabs.text(other)?.string.contains("kx") == true)
    #expect(tabs.client.drafts.text(for: agent) == "a")

    // The composer has the keyboard back, with the cursor after the draft.
    tabs.client.select(agent)
    try await tabs.drawn()
    await tabs.composerIsBack()
    try tabs.window.type("y")
    #expect(tabs.text(other)?.string.contains("y") == false)
    #expect(tabs.client.drafts.text(for: agent) == "ay")
  }

  /// A pane key to the pane beside the agent, and one back. The composer stayed on screen, so the
  /// next key goes where its cursor was.
  @MainActor @Test(arguments: [TabKind.editor, .writing, .terminal])
  func aComposerBesideAnotherPaneHasTheKeyboardBack(_ other: TabKind) async throws {
    let tabs = try await TabWindow.composing(from: other)
    defer { tabs.close() }
    tabs.leave(for: other)
    try await tabs.drawn()

    tabs.select(.agent)
    #expect(!tabs.hasKeyboard(other))
    try await tabs.typesInTheDraft()
  }

  /// The app stands still as the composer is given the keyboard back, for longer than it waits for
  /// it. A field that takes the keyboard selects its text: the next key would replace the draft.
  @MainActor @Test(arguments: [0, 1, 2, 3])
  func aComposerThatGetsTheKeyboardLateHasItsCursorBack(turns: Int) async throws {
    let tabs = try await TabWindow.composing(from: .editor)
    defer { tabs.close() }
    tabs.leave(for: .editor)
    try await tabs.drawn()

    tabs.select(.agent)
    tabs.layOut()
    await tabs.turns(turns)
    usleep(700_000)
    try await tabs.typesInTheDraft()
  }

  /// The pane the person goes to from the composer has the keyboard at once, and still once SwiftUI has
  /// told the composer that it lost it.
  @MainActor @Test(arguments: [TabKind.editor, .writing, .terminal], [false, true])
  func aPaneReachedFromAComposerKeepsTheKeyboard(_ other: TabKind, beside: Bool) async throws {
    let tabs = try await TabWindow.composing(from: other, beside: beside)
    defer { tabs.close() }
    tabs.leave(for: other)
    try await tabs.drawn()
    await tabs.turns(8)
    #expect(tabs.hasKeyboard(other), tabs.holder)
    try await tabs.rest()
    #expect(tabs.hasKeyboard(other), tabs.holder)
    try tabs.window.type("k")
    if let text = tabs.text(other) { #expect(text.string.contains("k")) }
    #expect(tabs.draft == "ac")
  }

  /// A click in a field as the composer is left: it keeps the keyboard, whatever the composer says then.
  @MainActor @Test func aFieldClickedAfterAComposerWasLeftKeepsTheKeyboard() async throws {
    let tabs = try await TabWindow.composing(from: .editor)
    defer { tabs.close() }
    tabs.select(.editor)
    #expect(tabs.window.makeFirstResponder(tabs.field))
    await tabs.turns(8)
    try await tabs.rest()
    try tabs.window.type("k")
    #expect(tabs.field.currentEditor()?.string == "k", tabs.holder)
    #expect(tabs.text(.editor)?.string.contains("k") == false)
  }

  /// Command-F, or the close of a pane, at once after the composer was left, and only then does the
  /// composer say that it lost the keyboard: the keys stay where they are held.
  @MainActor @Test(arguments: [false, true])
  func aComposerThatSaysLateItWasLeftEndsNoHold(closing: Bool) async throws {
    let tabs = TabWindow([.editor, .agent], beside: true)
    let held = tabs.holding()
    defer {
      held.removeFromSuperview()
      tabs.close()
    }
    try await tabs.drawn()
    try await tabs.compose("ac", caret: 1)
    tabs.leave(for: .editor)
    if closing { held.paneCloses() } else { held.fieldComing() }
    try #require(tabs.window.firstResponder === held)

    // As the composer says it, and then whenever this system does.
    for took in [false, true] {
      tabs.client.paneKeyboards.composerLeft(took: took, selected: TabKind.editor.paneId)
      #expect(tabs.window.firstResponder === held, tabs.holder)
    }
    await tabs.turns(8)
    try await tabs.rest()
    #expect(tabs.window.firstResponder === held, tabs.holder)
    guard !closing else { return }

    let key = try tabs.window.press("k")
    #expect(held.filter(key) == nil)
    #expect(tabs.window.makeFirstResponder(tabs.field))
    await tabs.wait { tabs.field.currentEditor()?.string == "k" }
    #expect(tabs.text(.editor)?.string.contains("k") == false)
  }

  /// The pane selected can be hidden, as when another one fills the window. A composer that says late
  /// what became of the keyboard gives it to no text that is not seen.
  @MainActor @Test(arguments: [false, true])
  func aComposerThatSaysLateItWasLeftGivesAHiddenTextNothing(took: Bool) async throws {
    let tabs = try await TabWindow.open(.editor)
    defer { tabs.close() }
    let text = try #require(tabs.text(.editor))
    var state = text.keyboard.state
    state.shown = false
    text.keyboard.update(text, state)
    try #require(tabs.window.firstResponder === tabs.window)

    tabs.client.paneKeyboards.composerLeft(took: took, selected: TabKind.editor.paneId)
    #expect(tabs.window.firstResponder === tabs.window, tabs.holder)
    #expect(!text.keyboard.state.shown)

    state.shown = true
    text.keyboard.update(text, state)
    #expect(tabs.hasKeyboard(.editor), tabs.holder)
  }

  /// Two pane keys, there and on, before the composer has the keyboard back or as it gets it: it does
  /// not keep it from the pane the person went on to, and has it, at its place, the next time.
  @MainActor @Test(arguments: [0, 1, 2, 5])
  func aComposerPassedOverTakesNoKeyboard(turns: Int) async throws {
    let tabs = try await TabWindow.composing(from: .editor)
    defer { tabs.close() }
    tabs.select(.editor)
    try await tabs.drawn()

    tabs.select(.agent)
    tabs.layOut()
    await tabs.turns(turns)
    tabs.select(.editor)
    try await tabs.drawn()
    try await tabs.rest()
    #expect(tabs.hasKeyboard(.editor), tabs.holder)

    tabs.select(.agent)
    try await tabs.typesInTheDraft()
  }

  /// There and back in one step, before the composer has said that it lost the keyboard. `told`:
  /// SwiftUI gave the composer the place of another text just before, one that fits in its draft.
  @available(macOS 15, *)
  @MainActor @Test(arguments: [false, true])
  func aComposerLeftForAMomentHasTheKeyboardBack(told: Bool) async throws {
    let tabs = try await TabWindow.composing(from: .editor)
    defer { tabs.close() }
    if told {
      let foreign = TextSelection(insertionPoint: "ac".endIndex)
      tabs.client.drafts.caret(for: TabKind.agent.paneId).take(foreign, in: "ac")
    }
    tabs.leave(for: .editor)
    tabs.select(.agent)
    try await tabs.typesInTheDraft()
  }

  /// A click in the pane that is not in the composer, as on a message to copy, selects the pane and
  /// leaves the keyboard out of the composer.
  @MainActor @Test func aClickBesideTheComposerGivesItNoKeyboard() async throws {
    let tabs = try await TabWindow.composing(from: .editor, caret: 2)
    defer { tabs.close() }
    tabs.select(.editor)
    try await tabs.drawn()

    tabs.client.selectByClick(TabKind.agent.paneId)
    try await tabs.drawn()
    try await tabs.rest()
    #expect(tabs.composing == nil)
    try tabs.window.type("b")
    #expect(tabs.draft == "ac")
  }

  /// A click in the draft selects the pane and then puts the cursor: it is not moved to where it was
  /// before. `restoring`: the composer was already to have the keyboard back, with that cursor.
  @MainActor @Test(arguments: [false, true])
  func aClickInTheDraftKeepsItsCursor(restoring: Bool) async throws {
    let tabs = try await TabWindow.composing(from: .editor, caret: 2)
    defer { tabs.close() }
    tabs.select(.editor)
    try await tabs.drawn()

    if restoring {
      tabs.select(.agent)
      tabs.layOut()
    } else {
      tabs.client.selectByClick(TabKind.agent.paneId)
    }
    let composer = try #require(tabs.composer)
    #expect(tabs.window.makeFirstResponder(composer))
    try #require(tabs.composing).setSelectedRange(NSRange(location: 1, length: 0))
    try await tabs.drawn()
    #expect(tabs.composing?.selectedRange() == NSRange(location: 1, length: 0), tabs.holder)
    try tabs.window.type("b")
    #expect(tabs.draft == "abc", tabs.holder)
  }

  /// The agent's pane is chosen while the palette is over the panes: its field keeps the keyboard,
  /// and the composer has it once the palette is gone.
  @MainActor @Test func aComposerTakesNoKeyboardFromAnOverlay() async throws {
    let tabs = try await TabWindow.composing(from: .editor)
    defer { tabs.close() }
    tabs.select(.editor)
    try await tabs.drawn(covered: true)
    #expect(tabs.window.makeFirstResponder(tabs.field))
    tabs.select(.agent)
    try await tabs.drawn(covered: true)
    try await tabs.rest()
    try tabs.window.type("k")
    #expect(tabs.field.currentEditor()?.string == "k")
    #expect(tabs.draft == "ac")

    try await tabs.drawn()
    await tabs.composerIsBack()
  }

  /// Two agents beside each other and nothing else. The second never had the keyboard, so nothing
  /// has it: a letter and Return go to neither, and least of all to the one the person left. All an
  /// engine hears is that the draft typed before is still there, which holds that agent's queue; the
  /// beat carries no text.
  @MainActor @Test func aKeyGoesToNoAgentThatWasLeft() async throws {
    let tabs = TabWindow([.secondAgent, .agent], beside: true)
    defer { tabs.close() }
    var sent: [RequestMethod] = []
    var drafts: [PaneDraftParams] = []
    tabs.client.requestStub = { method, params in
      sent.append(method)
      if method == .paneDraft { drafts.append(try params.decoded(PaneDraftParams.self)) }
      return .object([:])
    }
    try await tabs.drawn()
    try await tabs.compose("ac", caret: 1)
    let first = try #require(tabs.composing)

    tabs.select(.secondAgent)
    #expect(tabs.window.firstResponder !== first)
    try tabs.window.type("k\r")
    try await tabs.drawn()
    try await tabs.rest()
    #expect(tabs.composing == nil)
    try tabs.window.type("k\r")
    #expect(tabs.draft == "ac")
    #expect(tabs.client.drafts.text(for: TabKind.secondAgent.paneId) == "")
    #expect(sent.allSatisfy { $0 == .paneDraft }, "\(sent)")
    #expect(drafts.allSatisfy { $0.paneId == TabKind.agent.paneId && $0.active })

    tabs.select(.agent)
    await tabs.composerIsBack()
  }

  /// An overlay that takes no keyboard leaves it in the composer, which then has not to take it
  /// back: it is still noted for the next pane that is selected.
  @MainActor @Test func aComposerThatKeptTheKeyboardIsStillNoted() async throws {
    let tabs = try await TabWindow.composing(from: .editor)
    defer { tabs.close() }
    try await tabs.drawn(covered: true)
    #expect(tabs.composing != nil)
    try await tabs.drawn()
    try await tabs.rest()
    #expect(tabs.composing != nil)
    #expect(tabs.client.drafts.takeFocus(for: TabKind.agent.paneId))
  }

  /// The Replace field of an editor that goes behind a tab, where Return would change the file. An
  /// agent whose composer never had the keyboard does not take it.
  @MainActor @Test(arguments: [TabKind.agent, .terminal, .writing])
  func aFieldOfATabThatGoesBehindTakesNoKey(_ other: TabKind) async throws {
    let tabs = try await TabWindow.open(.editor, other)
    defer { tabs.close() }
    #expect(tabs.window.makeFirstResponder(tabs.field))
    try tabs.window.type("a")
    tabs.select(other)
    try tabs.window.type("k")
    try await tabs.drawn()
    try tabs.window.type("x")
    #expect(tabs.field.stringValue == "a")
  }

  /// A click in a field of the pane beside selects that pane and leaves the keyboard in the field.
  @MainActor @Test func aFieldThatIsClickedKeepsTheKeyboardWhenItsPaneIsSelected() async throws {
    let tabs = try await TabWindow.open(.writing, .editor, beside: true)
    defer { tabs.close() }
    let field = tabs.field
    #expect(tabs.window.makeFirstResponder(field))
    let click = try #require(
      NSEvent.mouseEvent(
        with: .leftMouseDown,
        location: field.convert(NSPoint(x: field.bounds.midX, y: field.bounds.midY), to: nil),
        modifierFlags: [], timestamp: 0, windowNumber: tabs.window.windowNumber, context: nil,
        eventNumber: 1, clickCount: 1, pressure: 1))
    for kind in [TabKind.writing, .editor] {
      try #require(tabs.text(kind)).keyboard.lastEvent = { click }
    }
    tabs.select(.editor)
    try tabs.window.type("k")
    try await tabs.drawn()
    try tabs.window.type("x")
    #expect(field.currentEditor()?.string == "kx")
  }

  /// The palette opens over the panes and closes, by Escape, while its field may still be there.
  @MainActor @Test(arguments: [TabKind.editor, .writing, .terminal])
  func aPaneHasTheKeyboardBackWhenAnOverlayCloses(_ kind: TabKind) async throws {
    let tabs = try await TabWindow.open(kind)
    defer { tabs.close() }
    #expect(tabs.hasKeyboard(kind))
    try await tabs.drawn(covered: true)
    #expect(!tabs.hasKeyboard(kind))
    #expect(tabs.window.makeFirstResponder(tabs.field))
    try await tabs.drawn()
    #expect(tabs.hasKeyboard(kind))
  }

  /// The last guard, should the keyboard stay in a text behind another tab all the same.
  @MainActor @Test(arguments: [TabKind.editor, .writing])
  func aTextBehindAnotherTabRefusesTheKey(_ hidden: TabKind) async throws {
    let tabs = try await TabWindow.open(.terminal, hidden)
    defer { tabs.close() }
    let text = try #require(tabs.text(hidden))
    let before = text.string
    var beeps = 0
    text.beep = { beeps += 1 }
    #expect(!text.acceptsFirstResponder)
    #expect(
      !text.validateUserInterfaceItem(
        NSMenuItem(title: "Paste", action: #selector(NSText.paste(_:)), keyEquivalent: "v")))
    text.keyDown(with: try tabs.window.press("k"))
    tabs.window.makeFirstResponder(text)
    #expect(beeps == 1)
    try tabs.window.type("k")
    #expect(text.string == before)
  }

  /// A text whose pane is not selected keeps the keyboard a click gave it, until a tab covers it.
  @MainActor @Test func aTextThatGoesBehindATabGivesTheKeyboardUp() async throws {
    let tabs = try await TabWindow.open(.writing, .editor)
    defer { tabs.close() }
    let text = try #require(tabs.text(.writing))
    text.keyboard.update(text, PaneKeyboard.State())
    #expect(tabs.window.makeFirstResponder(text))
    text.keyboard.update(text, PaneKeyboard.State(allowed: false))
    #expect(tabs.window.firstResponder === text)
    text.keyboard.update(text, PaneKeyboard.State(shown: false))
    #expect(tabs.window.firstResponder !== text)
  }
#endif
