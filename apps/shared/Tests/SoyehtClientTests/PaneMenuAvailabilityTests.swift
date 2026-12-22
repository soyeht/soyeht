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
  menu.reportWindow(main: true, appActive: true, at: 0)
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
  visible: CGRect = CGRect(x: -200, y: 0, width: 400, height: 232), time: TimeInterval = 30,
  intoField: Bool = false
) -> Bool {
  let click = PaneClick(
    point: CGPoint(x: x, y: 100), bounds: CGRect(x: 0, y: 0, width: 200, height: 200),
    visible: visible, inWindow: CGPoint(x: 200 + x, y: 100), time: time, intoField: intoField)
  return menu.clickSelectsPane(click, paneShown: shown)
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

@MainActor @Test func theClickThatBringsTheWindowForwardSelectsNothing() {
  let shown = menu()
  shown.reportWindow(main: false, appActive: false, at: 10)
  #expect(!clickRightPane(shown, at: 100), "the window is not the one worked in")
  shown.reportWindow(main: true, appActive: true, at: 20)
  #expect(!clickRightPane(shown, at: 100, time: 19.9), "the click that brought it forward")
  #expect(clickRightPane(shown, at: 100, time: 20.1))
  // A field takes the click that brings the window forward, and the keyboard goes there.
  #expect(clickRightPane(shown, at: 100, time: 19.9, intoField: true))
  shown.reportSheet(attached: true)
  #expect(!clickRightPane(shown, at: 100, time: 19.9, intoField: true), "under a sheet")
}

@MainActor @Test func theWindowIsWorkedInOnlyWhileItIsMainAndTheApplicationActive() {
  let shown = menu()
  shown.reportWindow(main: false, appActive: true, at: 10)
  #expect(!clickRightPane(shown, at: 100), "active, but another window is the main one")
  shown.reportWindow(main: true, appActive: false, at: 11)
  #expect(!clickRightPane(shown, at: 100), "main, in an application left behind")
  shown.reportWindow(main: true, appActive: true, at: 20)
  #expect(!clickRightPane(shown, at: 100, time: 15), "since both hold: the later report")
  shown.reportWindow(main: true, appActive: true, at: 25)
  #expect(clickRightPane(shown, at: 100, time: 22), "a repeated report does not move the time")
}

@MainActor @Test func aClickOnWhatFloatsOverAPaneIsNotAClickOnIt() {
  let shown = menu()
  shown.reportCover("rail", frame: CGRect(x: 0, y: 0, width: 260, height: 600))
  #expect(!clickRightPane(shown, at: 30), "under the rail")
  #expect(clickRightPane(shown, at: 100), "beside it")
  #expect(shown.isEnabled, "the commands stay")
  // The window closes and opens again: a view that lived through it has not reported anew.
  shown.windowClosed()
  shown.reportWindow(main: true, appActive: true, at: 0)
  #expect(!clickRightPane(shown, at: 30), "still under the rail")
  shown.reportCover("rail", frame: .null)
  #expect(clickRightPane(shown, at: 30))
}
