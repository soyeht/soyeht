#if os(macOS)
  import AppKit
  import SwiftUI

  /// When the view a pane is typed into takes its window's keyboard: once each time its pane is
  /// selected and each time it is drawn while its pane is, so a key needs no click first. It gives
  /// the keyboard up with the selection. After that it is wherever the person puts it.
  ///
  /// Each such view has one: the terminal, the text of the code editor and of a writing pane.
  @MainActor public final class PaneKeyboard {
    public struct State: Equatable, Sendable {
      var selected = false
      /// False while something over the panes has the keyboard (an overlay of the window). A sheet
      /// is a window of its own and needs none of this.
      var allowed = true
    }

    private(set) var state: State
    /// The view has not had the keyboard since its pane was selected or it was drawn.
    private var owed = true
    /// What the person did last, which a test has none of.
    var lastEvent: @MainActor () -> NSEvent? = { NSApplication.shared.currentEvent }

    init(_ state: State = State()) { self.state = state }

    public func update(_ view: NSView, _ state: State) {
      let old = self.state
      self.state = state
      let opens = state.allowed && !old.allowed
      if state.selected, !old.selected { owed = true }
      if !state.allowed, old.allowed, view.window?.firstResponder === view { owed = true }
      guard let window = view.window else { return }
      if !state.selected || !state.allowed {
        if old.selected, old.allowed, window.firstResponder === view {
          window.makeFirstResponder(nil)
        }
      } else if owed || (opens && !(window.firstResponder is any NSTextInputClient)) {
        take(view, in: window)
      }
    }

    /// For `viewDidMoveToWindow`.
    func moved(_ view: NSView) {
      guard let window = view.window else {
        owed = true
        return
      }
      if owed, state.selected, state.allowed { take(view, in: window) }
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

  extension EnvironmentValues {
    /// For the text of the pane this is in.
    @Entry public var paneKeyboard = PaneKeyboard.State()
  }

  extension View {
    /// Tells the text of the pane `paneId`, in this view, whether it takes the keyboard.
    public func paneKeyboard(of paneId: String, in client: EngineClient) -> some View {
      modifier(PaneKeyboardModifier(paneId: paneId, client: client))
    }
  }

  private struct PaneKeyboardModifier: ViewModifier {
    let paneId: String
    let client: EngineClient
    @Environment(\.terminalKeyboardInputEnabled) private var allowed

    func body(content: Content) -> some View {
      content.environment(
        \.paneKeyboard,
        PaneKeyboard.State(selected: client.selectedPaneId == paneId, allowed: allowed))
    }
  }
#endif
