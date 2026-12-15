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
