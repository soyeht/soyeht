import SoyehtClient
import SoyehtProtocol
import SwiftUI

extension Notification.Name {
  static let splitSoyehtPane = Notification.Name("splitSoyehtPane")
  static let moveSoyehtPaneFocus = Notification.Name("moveSoyehtPaneFocus")
  static let newSoyehtPane = Notification.Name("newSoyehtPane")
  static let closeSoyehtPane = Notification.Name("closeSoyehtPane")
  static let zoomSoyehtPane = Notification.Name("zoomSoyehtPane")
}

private struct PaneKeysActiveKey: FocusedValueKey {
  typealias Value = Bool
}

extension FocusedValues {
  /// Whether the window shows the panes, so the pane keys mean something. While it does not
  /// (the editor place, the texts), the keys are disabled and reach the text under the cursor.
  var paneKeysActive: Bool? {
    get { self[PaneKeysActiveKey.self] }
    set { self[PaneKeysActiveKey.self] = newValue }
  }
}

/// The Pane menu: split the focused pane, move the focus between panes, open and close one. The
/// keys are the contract's `paneShortcuts` with Command and Shift (ADR 0183), the scheme the older
/// Soyeht app used. The window carries the commands out (`WorkspaceWindow`), which knows the
/// focused pane and the room.
struct PaneCommands: Commands {
  @FocusedValue(\.paneKeysActive) private var active
  @FocusedValue(\.moveOffered) private var moveOffered

  var body: some Commands {
    CommandMenu("Pane") {
      item("New Pane", .newPane, post: .newSoyehtPane)
      Divider()
      item("Split Right", .splitRight, post: .splitSoyehtPane, object: PaneSplitAxis.columns)
      item("Split Down", .splitDown, post: .splitSoyehtPane, object: PaneSplitAxis.rows)
      Divider()
      move("Focus Pane to the Left", .focusLeft)
      move("Focus Pane to the Right", .focusRight)
      move("Focus Pane Above", .focusUp)
      move("Focus Pane Below", .focusDown)
      item("Focus Next Pane", .nextPane, post: .moveSoyehtPaneFocus, object: PaneFocusMove.next)
      item(
        "Focus Previous Pane", .previousPane, post: .moveSoyehtPaneFocus,
        object: PaneFocusMove.previous)
      Divider()
      item("Zoom Pane", .zoomPane, post: .zoomSoyehtPane)
      item("Close Pane", .closePane, post: .closeSoyehtPane)
      Divider()
      Button("Move to…") { NotificationCenter.default.post(name: .moveSoyehtPane, object: nil) }
        .disabled(active != true || moveOffered != true)
    }
    // Shift-Command-Z is Redo in a text and Zoom Pane elsewhere: the stock Redo item would take
    // the key before the Pane menu saw it (ADR 0184), so this one redoes when it can and zooms
    // when it cannot.
    CommandGroup(replacing: .undoRedo) {
      Button("Undo") { NSApp.sendAction(Selector(("undo:")), to: nil, from: nil) }
        .keyboardShortcut("z", modifiers: .command)
      Button("Redo") {
        if !NSApp.redoWhereThereIsSomething(), active == true {
          NotificationCenter.default.post(name: .zoomSoyehtPane, object: nil)
        }
      }
      .keyboardShortcut(PaneShortcut.zoomPane.keyEquivalent, modifiers: PaneShortcut.modifiers)
    }
  }

  private func item(
    _ title: String, _ shortcut: PaneShortcut, post name: Notification.Name, object: Any? = nil
  ) -> some View {
    Button(title) {
      // The composer keeps the arrows for its selection while it holds text.
      if shortcut.focusDirection != nil, NSApp.textKeepsPaneArrow() { return }
      NotificationCenter.default.post(name: name, object: object)
    }
    .keyboardShortcut(shortcut.keyEquivalent, modifiers: PaneShortcut.modifiers)
    .disabled(active != true)
  }

  private func move(_ title: String, _ shortcut: PaneShortcut) -> some View {
    item(
      title, shortcut, post: .moveSoyehtPaneFocus,
      object: shortcut.focusDirection.map(PaneFocusMove.toward))
  }
}
