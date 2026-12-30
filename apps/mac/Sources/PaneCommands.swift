import SoyehtClient
import SoyehtProtocol
import SwiftUI

extension Notification.Name {
  static let splitSoyehtPane = Notification.Name("splitSoyehtPane")
  static let moveSoyehtPaneFocus = Notification.Name("moveSoyehtPaneFocus")
  static let newSoyehtPane = Notification.Name("newSoyehtPane")
  static let closeSoyehtPane = Notification.Name("closeSoyehtPane")
  static let zoomSoyehtPane = Notification.Name("zoomSoyehtPane")
  static let stepSoyehtWorkspace = Notification.Name("stepSoyehtWorkspace")
}

/// The selector of the Edit menu's Undo. It goes to whatever has the keyboard (the code editor, a
/// writing pane, a plain text field), so it is named here and not on one of those.
@objc private protocol UndoAction {
  func undo(_ sender: Any?)
}

/// The Pane menu: split the focused pane, move the focus between panes, open and close one. The
/// keys are the contract's `paneShortcuts` with Command and Shift (ADR 0183), the scheme the older
/// Soyeht app used. The window carries the commands out (`PaneKeysHost`), where the focused pane
/// and the room are known.
struct PaneCommands: Commands {
  /// Read where it is drawn or used, not where the scene is built, so that a change is seen.
  let menu: PaneMenuAvailability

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
      item("Next Workspace", .nextWorkspace, post: .stepSoyehtWorkspace, object: 1)
      item("Previous Workspace", .previousWorkspace, post: .stepSoyehtWorkspace, object: -1)
      Divider()
      PaneMoveItem(menu: menu)
    }
    // Shift-Command-Z is Redo in a text and Zoom Pane elsewhere: the stock Redo item would take
    // the key before the Pane menu saw it (ADR 0184), so this one redoes when it can and zooms
    // when it cannot.
    CommandGroup(replacing: .undoRedo) {
      HistoryItems(menu: menu)
    }
  }

  private func item(
    _ title: String, _ shortcut: PaneShortcut, post name: Notification.Name, object: Any? = nil
  ) -> some View {
    PaneCommandItem(menu: menu, title: title, shortcut: shortcut, name: name, object: object)
  }

  private func move(_ title: String, _ shortcut: PaneShortcut) -> some View {
    item(
      title, shortcut, post: .moveSoyehtPaneFocus,
      object: shortcut.focusDirection.map(PaneFocusMove.toward))
  }
}

/// Undo and Redo, which under an overlay are its field's (`undoIsTheWindows`).
private struct HistoryItems: View {
  let menu: PaneMenuAvailability

  var body: some View {
    Button("Undo") {
      guard menu.undoIsTheWindows else { return NSApp.replayInOverlayField(.undo) }
      NSApp.sendAction(#selector(UndoAction.undo(_:)), to: nil, from: nil)
    }
    .keyboardShortcut("z", modifiers: .command)
    Button("Redo") {
      guard menu.undoIsTheWindows else { return NSApp.replayInOverlayField(.redo) }
      if !NSApp.redoWhereThereIsSomething(), menu.allows(.zoomPane) {
        NotificationCenter.default.post(name: .zoomSoyehtPane, object: nil)
      }
    }
    .keyboardShortcut(PaneShortcut.zoomPane.keyEquivalent, modifiers: PaneShortcut.modifiers)
  }
}

/// A command of the window outside the Pane menu: disabled, its key with it, while what is over
/// the window does not allow it (`PaneMenuAvailability.allows`).
struct WindowCommandItem: View {
  private let menu: PaneMenuAvailability
  private let title: String
  private let command: WindowCommand
  private let shortcut: KeyboardShortcut?
  private let action: () -> Void

  init(
    _ menu: PaneMenuAvailability, _ title: String, _ command: WindowCommand,
    _ shortcut: KeyboardShortcut? = nil, action: @escaping () -> Void
  ) {
    self.menu = menu
    self.title = title
    self.command = command
    self.shortcut = shortcut
    self.action = action
  }

  var body: some View {
    Button(title, action: action)
      .keyboardShortcut(shortcut)
      .disabled(!menu.allows(command))
  }
}

/// A toggle of the window outside the Pane menu: disabled, its key with it, while what is over
/// the window does not allow it (`PaneMenuAvailability.allows`).
struct WindowToggleItem: View {
  private let menu: PaneMenuAvailability
  private let title: String
  private let command: WindowCommand
  private let shortcut: KeyboardShortcut?
  @Binding private var isOn: Bool

  init(
    _ menu: PaneMenuAvailability, _ title: String, _ command: WindowCommand,
    _ shortcut: KeyboardShortcut? = nil, isOn: Binding<Bool>
  ) {
    self.menu = menu
    self.title = title
    self.command = command
    self.shortcut = shortcut
    _isOn = isOn
  }

  var body: some View {
    Toggle(title, isOn: $isOn)
      .keyboardShortcut(shortcut)
      .disabled(!menu.allows(command))
  }
}

/// "Move to…" (contract 26): enabled where the pane commands act and the selected pane can move. When it
/// cannot, a line under the item says why.
private struct PaneMoveItem: View {
  let menu: PaneMenuAvailability

  var body: some View {
    Button(ClientPolicy.moveMenu) {
      NotificationCenter.default.post(name: .moveSoyehtPane, object: nil)
    }
    .disabled(!menu.offersMove)
    if let reason = menu.moveReason { Text(verbatim: reason) }
  }
}

/// One item of the Pane menu: a view of its own, so that what it reads of the window is tracked.
/// While the pane commands do not act (the editor place, the texts, a sheet), it is disabled and
/// its keys reach the text under the cursor.
private struct PaneCommandItem: View {
  let menu: PaneMenuAvailability
  let title: String
  let shortcut: PaneShortcut
  let name: Notification.Name
  let object: Any?

  var body: some View {
    Button(title) {
      // The composer keeps the arrows for its selection while it holds text.
      if shortcut.focusDirection != nil, NSApp.textKeepsPaneArrow() { return }
      NotificationCenter.default.post(name: name, object: object)
    }
    .keyboardShortcut(shortcut.keyEquivalent, modifiers: PaneShortcut.modifiers)
    .disabled(!menu.allows(shortcut))
  }
}
