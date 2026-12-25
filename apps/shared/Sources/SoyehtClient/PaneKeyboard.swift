#if os(macOS)
  import AppKit
  import SwiftUI

  /// When the view a pane is typed into takes its window's keyboard: once each time its pane is
  /// selected and each time it is drawn while its pane is, so a key needs no click first. It gives
  /// the keyboard up with the selection, and a view behind another tab never has it. After that it
  /// is wherever the person puts it.
  ///
  /// Each such view has one: the terminal, the text of the code editor and of a writing pane.
  @MainActor public final class PaneKeyboard {
    public struct State: Equatable, Sendable {
      var selected = false
      /// False behind another tab, where the view stays in the window.
      var shown = true
      /// False while something over the panes has the keyboard (an overlay of the window). A sheet
      /// is a window of its own and needs none of this.
      var allowed = true
      /// The pane, and the keyboards of the client it is of.
      var paneId: String?
      var keyboards: PaneKeyboards?

      /// Whether what is typed is for this view.
      public var takes: Bool { selected && shown && allowed }
    }

    private(set) var state: State
    private weak var view: NSView?
    /// The view has not had the keyboard since its pane was selected or it was drawn.
    private var owed = true
    /// What the person did last, which a test has none of.
    var lastEvent: @MainActor () -> NSEvent? = { NSApplication.shared.currentEvent }

    init(_ state: State = State()) { self.state = state }

    public func update(_ view: NSView, _ state: State) {
      let old = self.state
      self.state = state
      self.view = view
      state.keyboards?.join(self)
      let opens = state.allowed && !old.allowed
      if state.selected, state.shown, !(old.selected && old.shown) { owed = true }
      if !state.allowed, old.allowed, view.window?.firstResponder === view { owed = true }
      guard let window = view.window else { return }
      if !state.takes {
        if old.takes || !state.shown, window.firstResponder === view {
          window.makeFirstResponder(nil)
        }
      } else if owed || (opens && !(window.firstResponder is any NSTextInputClient)) {
        take(view, in: window)
      }
    }

    /// For `viewDidMoveToWindow`.
    func moved(_ view: NSView) {
      self.view = view
      guard let window = view.window else {
        owed = true
        return
      }
      if owed, state.takes { take(view, in: window) }
    }

    /// Another pane is selected. A view with the keyboard gives it up; any other waits to be drawn.
    fileprivate func leave() {
      guard let view, state.selected, view.window?.firstResponder === view else { return }
      var left = state
      left.selected = false
      update(view, left)
    }

    /// Another pane is selected, and something else of the pane left has the keyboard: a field, whose
    /// Return can change its file, the composer of an agent, a web page. It gives the keyboard up,
    /// unless the click that selected the pane was in it, or something over the panes has it.
    fileprivate func clear() {
      guard state.allowed, let window = view?.window,
        window.firstResponder is any NSTextInputClient, !clickedField(in: window)
      else { return }
      window.makeFirstResponder(nil)
    }

    fileprivate func has(_ paneId: String?) -> Bool {
      guard state.paneId == paneId, let view else { return false }
      return view.window?.firstResponder === view
    }

    /// The pane is selected now, and so shown. Its view takes the keyboard, which nothing has. It may
    /// have taken it already and lost it: as a composer gives the keyboard up SwiftUI can draw the
    /// panes, and the keyboard this view takes then goes with the composer's.
    fileprivate func enter() {
      guard let view, let window = view.window, window.firstResponder === window else { return }
      owed = true
      var entered = state
      (entered.selected, entered.shown) = (true, true)
      update(view, entered)
    }

    /// The pane was selected before, and the composer of a pane left says only now what became of the
    /// keyboard. The view takes it as its pane was drawn last, which can be hidden.
    fileprivate func takeBack() {
      guard let view, let window = view.window, window.firstResponder === window else { return }
      owed = true
      update(view, state)
    }

    /// A view that is kept is drawn at another place, which need not take it out of its window.
    public func drawnAnew() { owed = true }

    private func take(_ view: NSView, in window: NSWindow) {
      owed = !clickedField(in: window) && !window.makeFirstResponder(view)
    }

    /// Whether the last thing the person did is a click in the field that has the keyboard: the
    /// find bar of a pane, which that click also selected.
    private func clickedField(in window: NSWindow) -> Bool {
      guard let event = lastEvent(), [.leftMouseDown, .leftMouseUp].contains(event.type),
        event.window == nil || event.window === window,
        let editor = window.firstResponder as? NSTextView, editor.isFieldEditor
      else { return false }
      let field = editor.delegate as? NSView ?? editor
      return field.convert(field.bounds, to: nil).contains(event.locationInWindow)
    }
  }

  /// The keyboards of the panes of one client. A selection moves the keyboard here, at once: the
  /// panes are drawn anew only later, and a key that already waits would go to the pane left.
  @MainActor final class PaneKeyboards: Equatable {
    private let all = NSHashTable<PaneKeyboard>.weakObjects()

    fileprivate func join(_ keyboard: PaneKeyboard) { all.add(keyboard) }

    func select(_ paneId: String?) {
      for keyboard in all.allObjects where keyboard.state.paneId != paneId { keyboard.leave() }
      clear(for: paneId)
      guard let paneId else { return }
      for keyboard in all.allObjects where keyboard.state.paneId == paneId { keyboard.enter() }
    }

    /// What has the keyboard gives it up, unless it is the text of the pane `paneId`.
    private func clear(for paneId: String?) {
      let all = self.all.allObjects
      if !all.contains(where: { $0.has(paneId) }) { for keyboard in all { keyboard.clear() } }
    }

    /// The composer of a pane left lost the keyboard, or `took` it after all. The pane selected,
    /// `paneId`, has it if nothing else does.
    func composerLeft(took: Bool, selected paneId: String?) {
      if took { clear(for: paneId) }
      guard let paneId else { return }
      for keyboard in all.allObjects where keyboard.state.paneId == paneId { keyboard.takeBack() }
    }

    nonisolated static func == (one: PaneKeyboards, other: PaneKeyboards) -> Bool {
      one === other
    }
  }

  /// Stands for the composer of an agent, a field of SwiftUI's that no `PaneKeyboard` is of, so
  /// that it too gives the keyboard up in the step that selects another pane, whatever the panes of
  /// the window are. It takes the keyboard by a rule of its own (`AgentConversationView`).
  struct ComposerPlace: NSViewRepresentable {
    let state: PaneKeyboard.State

    func makeCoordinator() -> PaneKeyboard { PaneKeyboard() }
    func makeNSView(context: Context) -> NSView { NSView() }

    func updateNSView(_ view: NSView, context: Context) {
      var place = state
      // Of no pane, so that a selection gives this view nothing.
      (place.selected, place.paneId) = (false, nil)
      context.coordinator.update(view, place)
    }
  }

  extension EngineClient {
    /// The person clicked in the pane, which selects it. The keyboard is where they clicked, so its
    /// composer does not take it back.
    public func selectByClick(_ paneId: String) {
      if selectedPaneId != paneId { _ = drafts.takeFocus(for: paneId) }
      select(paneId)
    }
  }

  extension EnvironmentValues {
    /// For the text of the pane this is in.
    @Entry public var paneKeyboard = PaneKeyboard.State()
  }

  extension View {
    /// Tells the text of the pane `paneId`, in this view, whether it takes the keyboard. `shown` is
    /// false for a pane that stays mounted behind another tab.
    public func paneKeyboard(
      of paneId: String, in client: EngineClient, shown: Bool = true
    ) -> some View {
      modifier(PaneKeyboardModifier(paneId: paneId, client: client, shown: shown))
    }
  }

  private struct PaneKeyboardModifier: ViewModifier {
    let paneId: String
    let client: EngineClient
    let shown: Bool
    @Environment(\.terminalKeyboardInputEnabled) private var allowed

    func body(content: Content) -> some View {
      content.environment(
        \.paneKeyboard,
        PaneKeyboard.State(
          selected: client.selectedPaneId == paneId, shown: shown, allowed: allowed,
          paneId: paneId, keyboards: client.paneKeyboards))
    }
  }
#endif
