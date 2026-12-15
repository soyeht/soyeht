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
