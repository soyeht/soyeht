#if os(macOS)
  import AppKit

  /// When the view a pane is typed into takes its window's keyboard: once each time its pane is
  /// selected and each time it is drawn while its pane is, so a key needs no click first. It gives
  /// the keyboard up with the selection. After that it is wherever the person puts it.
  ///
  /// Each such view has one: the terminal and the text of the code editor.
  @MainActor public final class PaneKeyboard {
    private var selected: Bool
    private var allowed = true
    /// The view has not had the keyboard since its pane was selected or it was drawn.
    private var owed = true
    /// What the person did last, which a test has none of.
    var lastEvent: @MainActor () -> NSEvent? = { NSApplication.shared.currentEvent }

    init(selected: Bool = false) { self.selected = selected }

    /// `allowed` is false while something over the panes has the keyboard (an overlay of the
    /// window). A sheet is a window of its own and needs none of this.
    public func update(_ view: NSView, selected: Bool, allowed: Bool = true) {
      let took = self.selected && self.allowed
      let opens = allowed && !self.allowed
      if selected, !self.selected { owed = true }
      if !allowed, self.allowed, view.window?.firstResponder === view { owed = true }
      (self.selected, self.allowed) = (selected, allowed)
      guard let window = view.window else { return }
      if !selected || !allowed {
        if took, window.firstResponder === view { window.makeFirstResponder(nil) }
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
      if owed, selected, allowed { take(view, in: window) }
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
#endif
