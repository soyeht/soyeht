import Foundation
import Testing

@testable import SoyehtClient

@MainActor private func menu(
  _ change: (inout PaneWindowFacts) -> Void = { _ in }
) -> PaneMenuAvailability {
  var facts = PaneWindowFacts(destination: .agents)
  change(&facts)
  let menu = PaneMenuAvailability()
  menu.report(facts)
  return menu
}

@MainActor @Test func thePaneMenuActsOnlyWhereTheWindowShowsThePanes() {
  #expect(!PaneMenuAvailability().isEnabled, "no window has reported yet")
  for destination in WorkspaceDestination.allCases {
    let shown = menu { $0.destination = destination }
    #expect(shown.isEnabled == (destination == .agents), "\(destination)")
  }
  let closed = menu()
  closed.windowClosed()
  #expect(!closed.isEnabled)
}

@MainActor @Test func everythingOverThePanesHoldsThePaneMenu() {
  let facts: [(String, WritableKeyPath<PaneWindowFacts, Bool>)] = [
    ("pairing", \.pairing), ("preferences", \.preferences), ("closing a pane", \.closingPane),
    ("closing a workspace", \.closingWorkspace), ("revoking a device", \.revokingDevice),
    ("slide show", \.slideShow), ("editor palette", \.editorPalette),
    ("new-pane chooser", \.newPaneChooser),
  ]
  for (name, fact) in facts {
    #expect(!menu { $0[keyPath: fact] = true }.isEnabled, "\(name)")
  }

  let shown = menu()
  shown.reportNeedsYou(shown: true)
  #expect(!shown.isEnabled, "Needs You")
  shown.reportNeedsYou(shown: false)
  shown.reportSheet(attached: true)
  #expect(!shown.isEnabled, "a sheet, an alert or a dialog")
  shown.reportSheet(attached: false)
  shown.report(minimized: true)
  #expect(!shown.isEnabled, "a minimized window")
  shown.report(minimized: false)
  #expect(shown.isEnabled)
}

/// Two panes side by side, 200 wide each, as AppKit describes the right one to itself: its visible
/// rectangle is the whole window's, the left pane included.
@MainActor private func clickRightPane(
  _ menu: PaneMenuAvailability, at x: CGFloat, shown: Bool = true,
  visible: CGRect = CGRect(x: -200, y: 0, width: 400, height: 232)
) -> Bool {
  menu.clickSelectsPane(
    at: CGPoint(x: x, y: 100), bounds: CGRect(x: 0, y: 0, width: 200, height: 200),
    visible: visible, paneShown: shown)
}

@MainActor @Test func aClickInsideAPaneSelectsItAndNoOther() {
  let shown = menu()
  #expect(clickRightPane(shown, at: 100))
  #expect(!clickRightPane(shown, at: -100), "a click in the pane beside")
  #expect(!clickRightPane(shown, at: 100, shown: false), "a hidden tab's pane")
  let scrolledOut = CGRect(x: 0, y: 0, width: 50, height: 200)
  #expect(!clickRightPane(shown, at: 100, visible: scrolledOut), "the part that is scrolled away")
  // The panes of the editor's place take clicks too, and so do the ones beside the chooser.
  #expect(clickRightPane(menu { $0.destination = .editor }, at: 100))
  #expect(clickRightPane(menu { $0.newPaneChooser = true }, at: 100))
}

@MainActor @Test func aClickOnWhatIsOverThePanesDoesNotSelectTheOneBeneath() {
  let preferences = menu { $0.preferences = true }
  let palette = menu { $0.editorPalette = true }
  let slideShow = menu { $0.slideShow = true }
  let needsYou = menu()
  needsYou.reportNeedsYou(shown: true)
  let sheet = menu()
  sheet.reportSheet(attached: true)
  for covered in [preferences, palette, slideShow, needsYou, sheet] {
    #expect(!clickRightPane(covered, at: 100))
  }
}
