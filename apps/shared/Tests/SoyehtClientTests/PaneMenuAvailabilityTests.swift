import Foundation
import SoyehtProtocol
import Testing

@testable import SoyehtClient

/// The view of the window that reports, unless a test has two.
private let view = UUID()

private func facts(_ change: (inout PaneWindowFacts) -> Void) -> PaneWindowFacts {
  var facts = PaneWindowFacts(destination: .agents)
  change(&facts)
  return facts
}

@MainActor private func menu(
  _ change: (inout PaneWindowFacts) -> Void = { _ in }
) -> PaneMenuAvailability {
  let menu = PaneMenuAvailability()
  menu.report(facts(change), by: view)
  menu.reportWindow(main: true, appActive: true, at: 0, by: view)
  return menu
}

@MainActor @Test func thePaneMenuActsOnlyWhereTheWindowShowsThePanes() {
  #expect(!PaneMenuAvailability().isEnabled, "no window has reported yet")
  for destination in WorkspaceDestination.allCases {
    let shown = menu { $0.destination = destination }
    #expect(shown.isEnabled == (destination == .agents), "\(destination)")
  }
  let closed = menu()
  closed.windowClosed(by: view)
  #expect(!closed.isEnabled)
}

@MainActor @Test func everythingOverThePanesHoldsThePaneMenu() {
  let facts: [(String, WritableKeyPath<PaneWindowFacts, Bool>)] = [
    ("pairing", \.pairing), ("closing a pane", \.closingPane),
    ("closing a workspace", \.closingWorkspace), ("revoking a device", \.revokingDevice),
  ]
  for (name, fact) in facts {
    #expect(!menu { $0[keyPath: fact] = true }.isEnabled, "\(name)")
  }

  let shown = menu()
  for overlay in WindowOverlay.allCases {
    shown.open(overlay)
    #expect(!shown.isEnabled, "\(overlay)")
    shown.close(overlay)
  }
  shown.reportSheet(attached: true, by: view)
  #expect(!shown.isEnabled, "a sheet, an alert or a dialog")
  shown.reportSheet(attached: false, by: view)
  shown.report(minimized: true, by: view)
  #expect(!shown.isEnabled, "a minimized window")
  shown.report(minimized: false, by: view)
  #expect(shown.isEnabled)
}

/// The menu item, its key and what carries it out all ask this.
@MainActor @Test func aPaneCommandThatCanDoNothingIsOff() {
  func allowed(_ change: @escaping (inout PaneWindowFacts) -> Void) -> Set<PaneShortcut> {
    let shown = menu(change)
    return Set(PaneShortcut.allCases.filter(shown.allows))
  }
  let all = Set(PaneShortcut.allCases)
  let ofTheEngine: Set<PaneShortcut> = [.newPane, .splitRight, .splitDown, .closePane]
  let workspaceKeys: Set<PaneShortcut> = [.nextWorkspace, .previousWorkspace]
  #expect(
    allowed {
      ($0.engineAnswers, $0.hasPanes, $0.selectedPaneId, $0.workspaceCount) = (true, true, "a", 2)
    } == all)
  #expect(
    allowed {
      ($0.engineAnswers, $0.hasPanes, $0.selectedPaneId, $0.workspaceCount) = (true, true, "a", 1)
    } == all.subtracting(workspaceKeys),
    "fewer than two workspaces")
  #expect(
    allowed { ($0.hasPanes, $0.selectedPaneId, $0.workspaceCount) = (true, "a", 2) }
      == all.subtracting(ofTheEngine),
    "drawn, its engine away")
  #expect(allowed { $0.engineAnswers = true } == [.newPane], "no pane in the workspace")
  #expect(
    allowed { ($0.engineAnswers, $0.hasPanes) = (true, true) }
      == [.newPane, .nextPane, .previousPane],
    "the selected pane closed: the keyboard still reaches the first and the last")
  #expect(allowed { _ in } == [], "a machine that is away, with no pane")

  let shown = menu {
    ($0.engineAnswers, $0.hasPanes, $0.selectedPaneId, $0.workspaceCount) = (true, true, "a", 2)
  }
  shown.open(.preferences)
  #expect(!all.contains(where: shown.allows), "nothing under an overlay")
}

/// The top bar's "+" also works from another place, and says why when it does not.
@MainActor @Test func theButtonOfANewPaneAsksOnlyTheEngineInView() {
  let shown = menu { ($0.destination, $0.engineAnswers) = (.editor, true) }
  #expect(shown.engineAnswers && shown.newPaneRefusal == nil && !shown.allows(.newPane))
  shown.report(facts { $0.destination = .editor }, by: view)
  #expect(!shown.engineAnswers && shown.newPaneRefusal != nil)
}

@MainActor @Test func moveToIsOfferedOnlyWhereThePaneMenuActsAndThePaneCanMove() {
  let shown = menu { $0.engineAnswers = true }
  #expect(!shown.offersMove && shown.moveReason == nil, "nobody said the pane can move")
  shown.reportMove(.disabled("Why not."), by: view)
  #expect(!shown.offersMove && shown.moveReason == "Why not.")
  shown.reportSheet(attached: true, by: view)
  #expect(shown.moveReason == nil, "the reason is of a command that would act")
  shown.reportSheet(attached: false, by: view)
  shown.reportMove(.enabled, by: view)
  #expect(shown.offersMove && shown.moveReason == nil)
  shown.reportSheet(attached: true, by: view)
  #expect(!shown.offersMove, "a sheet holds the commands")
  shown.reportSheet(attached: false, by: view)
  shown.report(facts { ($0.destination, $0.engineAnswers) = (.editor, true) }, by: view)
  #expect(!shown.offersMove, "another place than the agents")
  shown.report(facts { _ in }, by: view)
  #expect(!shown.offersMove, "the engine that would move it is away")
  shown.report(facts { $0.engineAnswers = true }, by: view)
  // The window is rebuilt for another machine: the view that goes takes back only its own.
  let next = UUID()
  shown.reportMove(.disabled("Of the view that goes."), by: view)
  shown.reportMove(nil, by: next)
  #expect(shown.moveReason == nil, "the new view shows no pane yet")
  shown.reportMove(.disabled("Of the new one."), by: next)
  shown.reportMove(.enabled, by: view)
  #expect(!shown.offersMove && shown.moveReason == "Of the new one.")
  shown.reportMove(.enabled, by: next)
  shown.moveReportEnded(by: view)
  #expect(shown.offersMove)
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
  shown.open(.newPane)
  #expect(clickRightPane(shown, at: 100))
}

@MainActor @Test func aClickOnWhatIsOverThePanesDoesNotSelectTheOneBeneath() {
  for overlay in WindowOverlay.allCases where overlay != .newPane {
    let covered = menu()
    covered.open(overlay)
    #expect(!clickRightPane(covered, at: 100), "\(overlay)")
  }
  let sheet = menu()
  sheet.reportSheet(attached: true, by: view)
  #expect(!clickRightPane(sheet, at: 100))
}

@MainActor @Test func theClickThatBringsTheWindowForwardSelectsNothing() {
  let shown = menu()
  shown.reportWindow(main: false, appActive: false, at: 10, by: view)
  #expect(!clickRightPane(shown, at: 100), "the window is not the one worked in")
  shown.reportWindow(main: true, appActive: true, at: 20, by: view)
  #expect(!clickRightPane(shown, at: 100, time: 19.9), "the click that brought it forward")
  #expect(clickRightPane(shown, at: 100, time: 20.1))
  // A field takes the click that brings the window forward, and the keyboard goes there.
  #expect(clickRightPane(shown, at: 100, time: 19.9, intoField: true))
  shown.reportSheet(attached: true, by: view)
  #expect(!clickRightPane(shown, at: 100, time: 19.9, intoField: true), "under a sheet")
}

@MainActor @Test func theWindowIsWorkedInOnlyWhileItIsMainAndTheApplicationActive() {
  let shown = menu()
  shown.reportWindow(main: false, appActive: true, at: 10, by: view)
  #expect(!clickRightPane(shown, at: 100), "active, but another window is the main one")
  shown.reportWindow(main: true, appActive: false, at: 11, by: view)
  #expect(!clickRightPane(shown, at: 100), "main, in an application left behind")
  shown.reportWindow(main: true, appActive: true, at: 20, by: view)
  #expect(!clickRightPane(shown, at: 100, time: 15), "since both hold: the later report")
  shown.reportWindow(main: true, appActive: true, at: 25, by: view)
  #expect(clickRightPane(shown, at: 100, time: 22), "a repeated report does not move the time")
}

@MainActor @Test func aClickOnWhatFloatsOverAPaneIsNotAClickOnIt() {
  let shown = menu()
  shown.reportCover("rail", frame: CGRect(x: 0, y: 0, width: 260, height: 600), by: view)
  #expect(!clickRightPane(shown, at: 30), "under the rail")
  #expect(clickRightPane(shown, at: 100), "beside it")
  #expect(shown.isEnabled, "the commands stay")
  // The window closes and opens again: a view that lived through it has not reported anew.
  shown.windowClosed(by: view)
  shown.reportWindow(main: true, appActive: true, at: 0, by: view)
  shown.report(PaneWindowFacts(destination: .agents), by: view)
  #expect(!clickRightPane(shown, at: 30), "still under the rail")
  shown.reportCover("rail", frame: .null, by: view)
  #expect(clickRightPane(shown, at: 30))
}

/// Showing another machine rebuilds the window's view: SwiftUI may tell of the new one first.
@MainActor @Test(arguments: [true, false])
func aWindowViewThatIsReplacedTakesBackOnlyItsOwnReports(newFirst: Bool) {
  let (shown, new) = (menu(), UUID())
  // What the old view said last must not outlive it.
  shown.open(.needsYou)
  shown.reportSheet(attached: true, by: view)
  shown.report(minimized: true, by: view)
  let old = { shown.windowClosed(by: view) }
  if !newFirst { old() }
  // AppKit's reports can come before the facts.
  shown.reportWindow(main: true, appActive: true, at: 0, by: new)
  shown.report(PaneWindowFacts(destination: .agents), by: new)
  if newFirst {
    shown.report(PaneWindowFacts(destination: .editor), by: view)
    shown.reportWindow(main: false, appActive: true, at: 1, by: view)
    old()
  }
  #expect(shown.isEnabled)
  #expect(clickRightPane(shown, at: 100))

  shown.reportSheet(attached: true, by: new)
  #expect(!shown.isEnabled, "the new view is the one listened to")
  shown.reportSheet(attached: false, by: new)
  shown.windowClosed(by: new)
  #expect(!shown.isEnabled, "the only view left is gone")
  #expect(!clickRightPane(shown, at: 100))
}

@MainActor @Test(arguments: [true, false])
func aCoverThatIsReplacedTakesBackOnlyItsOwnFrame(newFirst: Bool) {
  let (shown, old, new) = (menu(), UUID(), UUID())
  let rail = CGRect(x: 0, y: 0, width: 260, height: 600)
  shown.reportCover("rail", frame: rail, by: old)
  if !newFirst { shown.reportCover("rail", frame: .null, by: old) }
  shown.reportCover("rail", frame: rail, by: new)
  if newFirst { shown.reportCover("rail", frame: .null, by: old) }
  #expect(!clickRightPane(shown, at: 30), "under the new rail")
  shown.reportCover("rail", frame: .null, by: new)
  #expect(clickRightPane(shown, at: 30))
}

@MainActor @Test func unavailableDestinationsDisableOnlyTheirOwnMenuItems() {
  let shown = menu { $0.unavailableDestinations = [.web, .phone] }
  for destination in WorkspaceDestination.allCases {
    let expected = destination != .web && destination != .phone
    #expect(shown.allows(.showsDestination(destination)) == expected, "\(destination)")
  }
  shown.open(.preferences)
  for destination in WorkspaceDestination.allCases {
    #expect(!shown.allows(.showsDestination(destination)), "covered: \(destination)")
  }
}
