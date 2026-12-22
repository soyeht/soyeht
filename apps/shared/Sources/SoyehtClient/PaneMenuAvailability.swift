import Observation

/// Whether the Mac's Pane menu acts (ADR 0183): the window shows the panes and nothing is over
/// them. It is a fact about the window, which the window reports here and the menu reads. It does
/// not go through SwiftUI's focus system, so what has the keyboard (the code editor, a terminal,
/// a text field) cannot grey the menu.
@MainActor @Observable
public final class PaneMenuAvailability {
  public private(set) var isEnabled = false

  public init() {}

  /// The one rule, for the menu and for the window's own handling of the pane keys.
  public nonisolated static func acts(agentsPlace: Bool, sheetShown: Bool) -> Bool {
    agentsPlace && !sheetShown
  }

  public func windowShows(agentsPlace: Bool, sheetShown: Bool) {
    isEnabled = Self.acts(agentsPlace: agentsPlace, sheetShown: sheetShown)
  }

  /// No window shows the panes, so there is nothing for a pane command to act on.
  public func windowClosed() { isEnabled = false }
}
