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
  /// The height of the rail's list of `itemCount` items, in a column `available` points tall,
  /// whose content (the items and the room for a shadow above and below them) is `content` points
  /// tall. A list that fits is its content. One that does not fit ends on a row boundary: the
  /// room above the first item, then a whole number of items, each followed by the spacing, so
  /// the next item starts exactly at the list's end and none of it shows (nor its raised surface,
  /// when it is the selected one); the person scrolls for the rest.
  public static func listHeight(
    available: Double, content: Double, itemCount: Int, itemHeight: Double, spacing: Double,
    inset: Double
  ) -> Double {
    guard content > available else { return content }
    let row = itemHeight + spacing
    let fitting = ((available - inset) / row).rounded(.down)
    let rows = max(1, min(Double(itemCount), fitting))
    return inset + rows * row
  }
}
