#if os(macOS)
  import AppKit
  import Testing
  @testable import SoyehtClient

  /// A text of a pane, whose every change can be undone and redone.
  @MainActor private final class FieldText {
    let history: UndoManager
    var value = 0

    init(_ history: UndoManager) { self.history = history }

    func write(_ new: Int) {
      let old = value
      history.beginUndoGrouping()
      history.registerUndo(withTarget: self) { $0.write(old) }
      history.endUndoGrouping()
      value = new
    }
  }

  /// A field's editor whose undo manager has steps of its own and goes on all the same.
  private final class GoingOnEditor: NSTextView {
    final class Own: UndoManager {
      var goesOn: () -> Void = {}
      var went = 0
      override var undoCount: Int { 1 }
      override var redoCount: Int { 1 }
      override func undo() {
        went += 1
        goesOn()
      }
      override func redo() { undo() }
    }

    let own = Own()
    var told = 0
    override var undoManager: UndoManager? { own }
    override func didChangeText() { told += 1 }
  }

  @Suite @MainActor struct FieldUndoTests {
    /// No system's manager of a field does this with steps of its own left. One that did would take the
    /// panes' steps, which are put back.
    @available(macOS 14.4, *)
    @Test func aFieldsUndoThatGoesOnToThePanesIsPutBack() throws {
      _ = NSApplication.shared
      let window = NSWindow()
      window.isReleasedWhenClosed = false
      defer { window.close() }
      let panes = try #require(window.undoManager)
      panes.groupsByEvent = false
      let editor = GoingOnEditor()
      editor.isFieldEditor = true
      window.contentView?.addSubview(editor)
      #expect(window.makeFirstResponder(editor))
      let text = FieldText(panes)
      for (step, goesOn) in [
        (EditorHistoryDirection.undo, panes.undo), (.undo, panes.redo), (.redo, panes.undo),
      ] {
        for value in 1...3 { text.write(value) }
        if step == .undo { panes.undo() }
        let before = [text.value, panes.undoCount, panes.redoCount]
        let went = editor.own.went
        editor.own.goesOn = goesOn
        NSApplication.replayInField(step, of: window)
        #expect(editor.own.went == went + 1)
        #expect([text.value, panes.undoCount, panes.redoCount] == before, "\(step)")
        #expect(editor.told == 0, "nothing of the field changed")
        panes.removeAllActions()
      }
    }
  }
#endif
