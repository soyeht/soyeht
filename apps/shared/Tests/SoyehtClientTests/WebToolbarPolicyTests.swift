import Testing

@testable import SoyehtClient

@Test func aWideWebPaneKeepsEveryControlOnItsBar() {
  let plan = WebToolbarPolicy.plan(width: 1200)
  #expect(plan.onBar == WebToolbarControl.allCases)
  #expect(plan.inMenu.isEmpty)
  #expect(plan.pickShowsLabel && plan.showsServerLabel)
}

@Test func theLabelOfThePickControlGoesBeforeAnyControlLeavesTheBar() {
  // Find the widest bar at which the label no longer fits.
  var width = 1200.0
  while WebToolbarPolicy.plan(width: width).pickShowsLabel { width -= 1 }
  let plan = WebToolbarPolicy.plan(width: width)
  #expect(plan.onBar == WebToolbarControl.allCases, "the controls stay as icons")
  #expect(plan.inMenu.isEmpty)
}

@Test func theAddressKeepsItsRoomWhateverTheWidth() {
  for width in stride(from: 340.0, through: 1200.0, by: 5.0) {
    let plan = WebToolbarPolicy.plan(width: width)
    #expect(plan.addressWidth >= WebToolbarPolicy.addressMinimum, "width \(width): \(plan)")
  }
}

@Test func controlsLeaveTheBarLeastUsedFirstAndMoveToTheMenu() {
  let narrow = WebToolbarPolicy.plan(width: 480)
  #expect(!narrow.pickShowsLabel)
  #expect(narrow.inMenu.contains(.openExternally))
  #expect(!narrow.onBar.contains(.openExternally))
  #expect(Set(narrow.onBar).isDisjoint(with: Set(narrow.inMenu)))
  #expect(Set(narrow.onBar).union(narrow.inMenu) == Set(WebToolbarControl.allCases))
  // A narrower bar never has more on it.
  var onBar = WebToolbarControl.allCases.count
  for width in stride(from: 1200.0, through: 340.0, by: -10.0) {
    let count = WebToolbarPolicy.plan(width: width).onBar.count
    #expect(count <= onBar)
    onBar = count
  }
}

@Test func theHalfWindowWebPaneKeepsItsAddressReadable() {
  // About 640 points: a web pane beside an agent pane in a 1280-point window.
  let plan = WebToolbarPolicy.plan(width: 640)
  #expect(plan.addressWidth >= WebToolbarPolicy.addressMinimum)
  #expect(plan.onBar.contains(.pick))
}

@Test func theStatusBarKeepsToOneLineByDroppingTheLeastUsefulSegmentsFirst() {
  let text: [WebStatusSegment: Int] = [
    .localServer: 31, .viewport: 11, .console: 30, .session: 28,
  ]
  #expect(WebStatusPolicy.shown(width: 1000, characters: text) == WebStatusSegment.allCases)
  // About 640 points: the half of a 1280-point window.
  let half = WebStatusPolicy.shown(width: 640, characters: text)
  #expect(half.contains(.console))
  #expect(!half.contains(.localServer))
  #expect(WebStatusPolicy.shown(width: 120, characters: text) == [.console])
}

@Test func aSegmentWithNoTextIsNotDrawn() {
  let shown = WebStatusPolicy.shown(width: 1000, characters: [.console: 30, .session: 28])
  #expect(shown == [.console, .session])
}
