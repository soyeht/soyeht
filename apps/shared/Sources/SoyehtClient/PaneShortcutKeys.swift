import SoyehtProtocol
import SwiftUI

/// The Mac's spelling of the pane keys of `x-clientPolicy.paneShortcuts` (ADR 0183): Command and
/// Shift with the key of the contract. The menu and the window's key handling read these, so a
/// label cannot say a key that is not bound.
extension PaneShortcut {
  public static let modifiers: EventModifiers = [.command, .shift]

  /// What a menu item is bound to. A symbol is the character Shift makes of its key (`|`, `_`),
  /// which is what AppKit matches a Shift chord on; an arrow is the arrow.
  public var keyEquivalent: KeyEquivalent {
    switch self {
    case .focusLeft: .leftArrow
    case .focusRight: .rightArrow
    case .focusUp: .upArrow
    case .focusDown: .downArrow
    case .nextWorkspace: .pageDown
    case .previousWorkspace: .pageUp
    case .splitRight, .splitDown, .nextPane, .previousPane, .newPane, .closePane, .zoomPane:
      KeyEquivalent(Character(typed))
    }
  }

  /// Where a Command-Shift arrow moves the focus; nil for a key that is not an arrow.
  public var focusDirection: PaneBoardDirection? {
    switch self {
    case .focusLeft: .left
    case .focusRight: .right
    case .focusUp: .up
    case .focusDown: .down
    case .splitRight, .splitDown, .nextPane, .previousPane, .newPane, .closePane, .zoomPane,
      .nextWorkspace, .previousWorkspace:
      nil
    }
  }
}

#if os(macOS)
  import AppKit

  extension NSEvent {
    /// True for Command-Shift with an arrow and nothing else: the pane focus keys, and in a
    /// text view the chord that extends the selection by a line or to the document's ends.
    public var isPaneArrowChord: Bool {
      guard type == .keyDown else { return false }
      let flags = modifierFlags.intersection(.deviceIndependentFlagsMask)
        .subtracting([.function, .numericPad])
      guard flags == [.command, .shift] else { return false }
      return [.upArrow, .downArrow, .leftArrow, .rightArrow].contains(
        specialKey ?? .backspace)
    }
  }

  extension NSTextView {
    /// A text view that holds a pane's document (the code editor, a text) keeps the pane arrow
    /// chord for its selection, as it keeps Command-D: the menu would otherwise take the key
    /// before the view reads it. Returns whether the view took the event.
    public func keepsPaneArrowChord(_ event: NSEvent) -> Bool {
      guard event.isPaneArrowChord, window?.firstResponder === self else { return false }
      keyDown(with: event)
      return true
    }
  }

  extension NSApplication {
    /// A text that holds text keeps the pane arrow chord for its selection, as the agent composer
    /// does while it has something typed in it (ADR 0183): the menu took the key before the text
    /// saw it, so the chord is handed back to the text view that has the keyboard. An empty text
    /// has nothing to select, and the arrows move the pane focus. True when the text took it.
    @MainActor public func textKeepsPaneArrow() -> Bool {
      Self.textKeepsPaneArrow(currentEvent, in: keyWindow)
    }

    @MainActor static func textKeepsPaneArrow(_ event: NSEvent?, in window: NSWindow?) -> Bool {
      guard let event, event.isPaneArrowChord,
        let text = window?.firstResponder as? NSTextView, !text.string.isEmpty
      else { return false }
      text.keyDown(with: event)
      return true
    }

    /// Shift-Command-Z is Redo in a text and Zoom Pane elsewhere (ADR 0184). The Edit menu's Redo
    /// would take the key first and the Pane menu's item would never see it, so the window's Redo
    /// item calls this: it redoes when whatever has the keyboard can, and says whether it did.
    @MainActor public func redoWhereThereIsSomething() -> Bool {
      Self.redo(in: keyWindow)
    }

    /// Undo or Redo of the Edit menu while an overlay of the key window has the keyboard: only what was
    /// typed in the overlay's field.
    @MainActor public func replayInOverlayField(_ step: EditorHistoryDirection) {
      Self.replayInField(step, of: keyWindow)
    }

    /// A text field's editor has an undo manager of its own that goes on to the window's, where the
    /// panes' texts are: undo does when it has nothing left, and redo as soon as the window has
    /// something to redo, so then there is no redo here.
    @MainActor static func replayInField(_ step: EditorHistoryDirection, of window: NSWindow?) {
      guard #available(macOS 14.4, *), let panes = window?.undoManager,
        let editor = window?.firstResponder as? NSTextView, editor.isFieldEditor,
        let own = editor.undoManager, own !== panes
      else { return }
      switch step {
      case .undo:
        guard own.undoCount > 0, sparing(panes, own.undo) else { return }
      case .redo:
        guard own.redoCount > 0, panes.redoCount == 0, sparing(panes, own.redo) else { return }
      }
      // The undo manager does not say so itself, and SwiftUI would keep the text of before.
      editor.didChangeText()
    }

    /// Does `replay`, and puts back a step it took of `panes`, whatever this system's manager of a field
    /// goes on to. False when it took one: the field then has nothing new to tell.
    @available(macOS 14.4, *)
    @MainActor private static func sparing(_ panes: UndoManager, _ replay: () -> Void) -> Bool {
      let (undos, redos) = (panes.undoCount, panes.redoCount)
      replay()
      if panes.redoCount > redos {
        panes.redo()
      } else if panes.undoCount > undos {
        panes.undo()
      } else {
        return true
      }
      return false
    }

    /// A responder of the chain that has a `redo:` of its own (the code editor, which keeps the
    /// engine's history and no undo manager) takes it; otherwise the undo manager of what has the
    /// keyboard does, when it has something to redo.
    @MainActor static func redo(in window: NSWindow?) -> Bool {
      let redo = Selector(("redo:"))
      var responder = window?.firstResponder
      while let current = responder, !(current is NSWindow) {
        if current.responds(to: redo) {
          return NSApp.sendAction(redo, to: current, from: nil)
        }
        responder = current.nextResponder
      }
      guard let manager = window?.firstResponder?.undoManager, manager.canRedo else {
        return false
      }
      manager.redo()
      // As in `replayInField`: SwiftUI would keep the text of before.
      if let field = window?.firstResponder as? NSTextView, field.isFieldEditor {
        field.didChangeText()
      }
      return true
    }
  }
#endif
