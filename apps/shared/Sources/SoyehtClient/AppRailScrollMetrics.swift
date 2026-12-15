import SoyehtTheme

/// The room the rail's scrolling list keeps around its items. The list clips to its own frame (an
/// item that scrolls out of sight must not draw over the usage rings, the gear or the top bar),
/// so the raised active item's shadow has to fit inside the list.
public enum AppRailScrollMetrics {
  /// How far the shadows of a raised surface reach past its edge: the larger offset of the
  /// light and dark shadows plus their blur radius (half the blur the token names).
  public static func shadowReach(of elevation: DesignTokens.Elevation) -> Double {
    max(
      Double(elevation.lightOffset + elevation.lightBlur / 2),
      Double(elevation.darkOffset + elevation.darkBlur / 2))
  }
}

extension AppRailScrollMetrics {
  /// The height of the rail's list inside a column `available` points tall, whose content (the
  /// items, the usage rings and the room for a shadow) is `content` points tall. A list that fits
  /// fills the column, so its rings rest at the bottom with nothing to scroll. One that does not
  /// fit shows a whole number of its `itemCount` items at rest, with the shadow room above the
  /// first and below the last, so it never ends on a sliced item or ring (the divider and the
  /// rings after the items wait below, a scroll away); the person scrolls for the rest.
  public static func listHeight(
    available: Double, content: Double, itemCount: Int, itemHeight: Double, spacing: Double,
    inset: Double
  ) -> Double {
    guard content > available else { return available }
    let fitting = ((available - 2 * inset + spacing) / (itemHeight + spacing)).rounded(.down)
    let rows = max(1, min(Double(itemCount), fitting))
    return 2 * inset + rows * itemHeight + (rows - 1) * spacing
  }
}
