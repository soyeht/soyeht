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
