import SoyehtTheme
import Testing

@testable import SoyehtClient

@Test func aShadowReachesItsOffsetPlusItsBlurRadius() {
  #expect(AppRailScrollMetrics.shadowReach(of: .pill) == 11)
  #expect(AppRailScrollMetrics.shadowReach(of: .chip) == 5.5)
  // The unequal pair: the dark shadow reaches further.
  #expect(AppRailScrollMetrics.shadowReach(of: .balloon) == 13)
}

@Test func theRailsListKeepsTheActiveItemsShadowInsideItsClip() {
  let reach = AppRailScrollMetrics.shadowReach(of: .pill)
  // The horizontal margin the list leaves beside an item is what the rail is wider than it.
  let margin = Double(DesignTokens.Layout.railWidth - DesignTokens.Layout.railButtonSize) / 2
  // At most the faint tail of the shadow is cut at the side.
  #expect(reach - margin <= 1)
}

@Test func aListThatDoesNotFitEndsWhereTheNextItemStartsAndShowsNoSliverOfIt() {
  let (count, item, spacing, inset) = (9, 36.0, 6.0, 11.0)
  let content = 2 * inset + Double(count) * item + Double(count - 1) * spacing
  func height(_ available: Double) -> Double {
    AppRailScrollMetrics.listHeight(
      available: available, content: content, itemCount: count, itemHeight: item,
      spacing: spacing, inset: inset)
  }
  // Everything fits: the list is its content, with nothing to scroll.
  #expect(height(content) == content)
  #expect(height(content + 100) == content)
  // Item i (from 0) spans [top(i), top(i) + item] inside the list, below the room above it.
  func top(_ index: Int) -> Double { inset + Double(index) * (item + spacing) }
  for available in stride(from: 60.0, to: content, by: 1) {
    let list = height(available)
    #expect(list <= max(available, inset + item + spacing))
    // The first item is whole, with its shadow's room above it.
    #expect(top(0) == inset)
    let shown = Int(((list - inset) / (item + spacing)).rounded())
    // Every item that shows ends inside the list, and the first one that does not starts at or
    // past its end: no sliver of it, and none of the shadow it draws when it is selected.
    #expect(shown >= 1)
    #expect(top(shown - 1) + item <= list)
    if shown < count { #expect(top(shown) >= list) }
  }
  // A few values: 5 items are 11 + 5 * 42 = 221, and a sixth fits at 263.
  #expect(height(240) == 221)
  #expect(height(262) == 221)
  #expect(height(263) == 263)
}

/// Lays the rail's column out the way `AppRail` does and returns where its children end.
private func railChildrenEnd(height: Double, ringCount: Int) -> Double {
  let fixed = AppRailScrollMetrics.fixedHeight(ringCount: ringCount)
  let inset = AppRailScrollMetrics.shadowReach(of: AppRailScrollMetrics.activeElevation)
  let count = 9
  let item = Double(DesignTokens.Layout.railButtonSize)
  let spacing = AppRailScrollMetrics.columnSpacing
  let content = 2 * inset + Double(count) * item + Double(count - 1) * spacing
  // The list takes what the fixed part leaves, as the rail's flexible child does.
  let list = AppRailScrollMetrics.listHeight(
    available: height - fixed, content: content, itemCount: count, itemHeight: item,
    spacing: spacing, inset: inset)
  return fixed + list
}

@Test func theRailsChildrenNeverOverlapFromItsFloorUp() {
  for rings in 0...4 {
    let floor = AppRailScrollMetrics.minimumHeight(ringCount: rings)
    for height in stride(from: floor, through: 900, by: 1) {
      #expect(railChildrenEnd(height: height, ringCount: rings) <= height, "\(rings) at \(height)")
    }
    // The floor leaves the list exactly one whole item under the room for a shadow.
    let list =
      railChildrenEnd(height: floor, ringCount: rings)
      - AppRailScrollMetrics.fixedHeight(ringCount: rings)
    let row = Double(DesignTokens.Layout.railButtonSize) + AppRailScrollMetrics.columnSpacing
    #expect(
      list == AppRailScrollMetrics.shadowReach(of: AppRailScrollMetrics.activeElevation) + row)
  }
}

@Test func aListInLessRoomThanItsFloorStaysInsideIt() {
  #expect(
    AppRailScrollMetrics.listHeight(
      available: 30, content: 394, itemCount: 9, itemHeight: 36, spacing: 6, inset: 11) == 30)
  #expect(
    AppRailScrollMetrics.listHeight(
      available: -5, content: 394, itemCount: 9, itemHeight: 36, spacing: 6, inset: 11) == 0)
}

@Test func theMacsMinimumWindowHeightHoldsTheRailsFloor() {
  let rings = 4
  let policy = PaneLayoutWindowPolicy(
    minimumExercisedViewport: PaneLayoutSize(width: 375, height: 375),
    largestPaneFootprintWidth: 400, smallestPaneFootprintHeight: 100,
    standardHorizontalInset: 24, topInset: 8, topBarHeight: 40, paneVerticalInset: 24,
    railWidth: 56, railMinimumHeight: AppRailScrollMetrics.minimumHeight(ringCount: rings))
  let viewportHeight = policy.minimumWindowHeight - policy.verticalOverhead
  #expect(viewportHeight == AppRailScrollMetrics.minimumHeight(ringCount: rings))
  #expect(railChildrenEnd(height: viewportHeight, ringCount: rings) <= viewportHeight)
}

@Test func aSelectedItemOutsideTheListsViewDrawsNoRaisedSurface() {
  // 9 items of 36 with 6 between, a shadow room of 11, and a list that shows the first 5.
  let (item, spacing, inset) = (36.0, 6.0, 11.0)
  let list = inset + 5 * (item + spacing)
  func shows(_ index: Int, at offset: Double = 0) -> Bool {
    AppRailScrollMetrics.showsRaisedSurface(
      itemIndex: index, scrollOffset: offset, listHeight: list, itemHeight: item,
      spacing: spacing, inset: inset)
  }
  for index in 0..<5 { #expect(shows(index), "\(index)") }
  for index in 5..<9 { #expect(!shows(index), "\(index)") }
  // Scrolled to the end, the last items show and the first ones, out of sight above, do not.
  let end = 4 * (item + spacing)
  for index in 4..<9 { #expect(shows(index, at: end), "\(index)") }
  for index in 0..<3 { #expect(!shows(index, at: end), "\(index)") }
}

/// The floor of the four-ring rail, added up from its parts by hand and not from the metrics'
/// own constants, so dropping or double-counting one child (the gear, a gap, the divider) fails.
@Test func theFourRingRailsFloorIsTheSumOfItsChildren() {
  let padding = 2.0 * 12  // the room above and below everything
  let divider = 1.0 + 2 * 2  // the hairline and the room around it
  let rings = 4.0 * 55  // a ring and its percentage
  let gear = 36.0
  let gaps = 6.0 * 6  // seven children: list, divider, four rings, gear
  let shadowRoom = 11.0  // the active item's shadow above the one whole item the list keeps
  let oneItem = 36.0 + 6  // an item and the gap after it
  #expect(
    AppRailScrollMetrics.fixedHeight(ringCount: 4) == padding + divider + rings + gear + gaps)
  #expect(
    AppRailScrollMetrics.minimumHeight(ringCount: 4)
      == padding + divider + rings + gear + gaps + shadowRoom + oneItem)
  #expect(AppRailScrollMetrics.minimumHeight(ringCount: 4) == 374)
}
