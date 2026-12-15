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

@Test func aListThatFitsFillsTheColumnAndOneThatDoesNotShowsWholeItems() {
  func height(_ available: Double, content: Double) -> Double {
    AppRailScrollMetrics.listHeight(
      available: available, content: content, itemCount: 9, itemHeight: 36, spacing: 6,
      inset: 11)
  }
  // Everything fits: the list is the column, so the bottom rings rest at its end.
  #expect(height(700, content: 640) == 700)
  #expect(height(640, content: 640) == 640)
  // It does not fit: 5 items and the room around them are 11 + 5 * 36 + 4 * 6 + 11 = 226.
  #expect(height(250, content: 640) == 226)
  #expect(height(267, content: 640) == 226)
  // One more point and a sixth item fits whole: 226 + 42 = 268.
  #expect(height(268, content: 640) == 268)
  // Room for every item and a slice of the rings: the list ends on the last item, not the slice.
  // 9 items: 11 + 9 * 36 + 8 * 6 + 11 = 394.
  #expect(height(450, content: 640) == 394)
  // Never shorter than one item and its room, and never taller than the column.
  #expect(height(10, content: 640) == 11 + 36 + 11)
  for available in stride(from: 120.0, through: 600.0, by: 7) {
    #expect(height(available, content: 700) <= max(available, 58))
  }
}
