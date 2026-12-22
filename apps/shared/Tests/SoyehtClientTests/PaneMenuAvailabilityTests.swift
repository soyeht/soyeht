import Foundation
import Testing

@testable import SoyehtClient

@MainActor @Test func thePaneMenuActsOnlyWhileTheWindowShowsThePanes() {
  let menu = PaneMenuAvailability()
  #expect(!menu.isEnabled, "no window has reported yet")

  menu.windowShows(agentsPlace: true, sheetShown: false)
  #expect(menu.isEnabled)
  menu.windowShows(agentsPlace: false, sheetShown: false)
  #expect(!menu.isEnabled, "another place shows no arrangement")
  menu.windowShows(agentsPlace: true, sheetShown: true)
  #expect(!menu.isEnabled, "a question is over the panes")

  menu.windowShows(agentsPlace: true, sheetShown: false)
  menu.windowClosed()
  #expect(!menu.isEnabled)
}

/// What has the keyboard must not decide the menu. SwiftUI's focused values are a matter of the
/// keyboard, and a menu that read its availability through them was grey while the code editor,
/// an AppKit view, had it. No window can be opened here, so the Mac sources are read instead.
@Test func thePaneMenuDoesNotReadItsAvailabilityThroughTheFocusSystem() throws {
  let sources = URL(fileURLWithPath: #filePath).deletingLastPathComponent()
    .appendingPathComponent("../../../mac/Sources").standardizedFileURL
  for name in ["PaneCommands.swift", "PaneKeysHost.swift", "WorkspaceWindow.swift"] {
    let source = try String(contentsOf: sources.appendingPathComponent(name), encoding: .utf8)
    for wrapper in ["@FocusedValue", "focusedSceneValue", "focusedValue("] {
      #expect(!source.contains(wrapper), "\(name) uses \(wrapper)")
    }
  }
}
