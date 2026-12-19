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

/// The width of the bar in a web pane at its floor: the viewport the floor keeps.
private let webFloorWidth = PaneLayoutContentMetrics.webViewportFixture.width

/// What a plan draws, from its edge to its edge: the padding, back, forward and reload, the
/// address, the controls on the bar and the "…" menu, with the gaps between them.
private func drawnWidth(_ plan: WebToolbarPlan) -> Double {
  let controls = plan.onBar.reduce(0) {
    $0 + WebToolbarPolicy.width(of: $1, pickShowsLabel: plan.pickShowsLabel)
  }
  let menu = plan.inMenu.isEmpty ? 0 : WebToolbarPolicy.iconWidth
  let cells = WebToolbarPolicy.alwaysOnBar + 1 + plan.onBar.count + (plan.inMenu.isEmpty ? 0 : 1)
  return 2 * WebToolbarPolicy.sidePadding + Double(WebToolbarPolicy.alwaysOnBar)
    * WebToolbarPolicy.iconWidth + plan.addressWidth + controls + menu
    + WebToolbarPolicy.gap * Double(cells - 1)
}

@Test func theBarOfAPaneAtItsFloorFitsWithTheAddressReadable() {
  let plan = WebToolbarPolicy.plan(width: webFloorWidth)
  #expect(plan.addressWidth >= WebToolbarPolicy.addressMinimum, "\(plan)")
  #expect(drawnWidth(plan) <= webFloorWidth + 0.001, "the bar overflows the floor: \(plan)")
  #expect(!plan.inMenu.isEmpty, "the controls that do not fit are in the menu")
}

@Test func noWidthFromTheFloorUpDrawsAWiderBarThanItHas() {
  for width in stride(from: webFloorWidth, through: 1200.0, by: 1.0) {
    let plan = WebToolbarPolicy.plan(width: width)
    #expect(drawnWidth(plan) <= width + 0.001, "width \(width): \(plan)")
  }
}

@Test func theAddressKeepsItsRoomWhateverTheWidth() {
  for width in stride(from: webFloorWidth, through: 1200.0, by: 5.0) {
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
  for width in stride(from: 1200.0, through: webFloorWidth, by: -10.0) {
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

@Test func theStatusBarOfAPaneAtItsFloorKeepsTheConsoleOnOneLine() {
  // The bar's room is the pane's floor less the padding at each end.
  let room = webFloorWidth - 2 * Double(DesignTokens.Space.x12)
  let text: [WebStatusSegment: Int] = [
    .localServer: 31, .viewport: 11, .console: 30, .session: 28,
  ]
  let shown = WebStatusPolicy.shown(width: room, characters: text)
  #expect(shown.contains(.console))
  let drawn = shown.reduce(0.0) {
    $0 + Double(text[$1] ?? 0) * WebStatusPolicy.characterWidth
      + ($1 == .console ? WebStatusPolicy.consoleIconWidth : 0)
  }
  #expect(drawn + WebStatusPolicy.gap * Double(shown.count) <= room)
}

@Test func theGapBeforeTheConsoleCountsWhenTheSegmentsAreFitted() {
  // Two segments: their text, one gap between them and one to the spacer.
  let text: [WebStatusSegment: Int] = [.viewport: 10, .console: 10]
  let needed =
    20 * WebStatusPolicy.characterWidth + WebStatusPolicy.consoleIconWidth
    + 2 * WebStatusPolicy.gap
  #expect(WebStatusPolicy.shown(width: needed, characters: text) == [.viewport, .console])
  #expect(WebStatusPolicy.shown(width: needed - 1, characters: text) == [.console])
}

@Test func aSegmentWithNoTextIsNotDrawn() {
  let shown = WebStatusPolicy.shown(width: 1000, characters: [.console: 30, .session: 28])
  #expect(shown == [.console, .session])
}
