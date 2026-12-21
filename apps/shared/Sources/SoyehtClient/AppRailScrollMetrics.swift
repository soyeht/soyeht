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
    // Never past the room it was given: below the rail's floor the list scrolls in what is left.
    return min(max(0, available), inset + rows * row)
  }

  /// Whether the raised surface of the selected item at `itemIndex` is drawn. The surface casts
  /// its light shadow up and its dark one down, so one that scrolled out of the list would still
  /// put a solid band at the list's edge: it is drawn only while the item shows at least as much
  /// as its own spacing from the list's edge.
  public static func showsRaisedSurface(
    itemIndex: Int, scrollOffset: Double, listHeight: Double, itemHeight: Double, spacing: Double,
    inset: Double
  ) -> Bool {
    let top = inset + Double(itemIndex) * (itemHeight + spacing)
    return top + itemHeight > scrollOffset + spacing && top < scrollOffset + listHeight - spacing
  }
}

extension AppRailScrollMetrics {
  /// Where to scroll the rail's list so the item at `itemIndex` shows whole with room for its
  /// shadow, or `nil` when it already does. Only row-aligned offsets are returned, so the top
  /// edge of the list falls between two items and never through one: an item above the view goes
  /// to the first row, and one below goes to the last row but one, which leaves the list's last
  /// `inset` points (where the list fades out) clear of it. At the end of the list the last item
  /// ends where that fade begins, and the offset is the list's own end.
  public static func revealOffset(
    itemIndex: Int, itemCount: Int, scrollOffset: Double, listHeight: Double, itemHeight: Double,
    spacing: Double, inset: Double
  ) -> Double? {
    let row = itemHeight + spacing
    let top = inset + Double(itemIndex) * row
    let content = 2 * inset + Double(itemCount) * itemHeight + Double(itemCount - 1) * spacing
    let end = max(0, content - listHeight)
    let shownTop = top - scrollOffset
    let fits =
      shownTop >= inset - spacing + 1 && shownTop + itemHeight <= listHeight - inset + 0.5
    guard !fits else { return nil }
    let rows = ((listHeight - inset) / row).rounded(.down)
    let firstRow = Double(itemIndex) - max(rows - 2, 0)
    let target = shownTop < inset - spacing + 1 ? Double(itemIndex) * row : firstRow * row
    return min(max(0, target), end)
  }
}

extension AppRailScrollMetrics {
  /// The raised surface of the rail's active item.
  public static let activeElevation = DesignTokens.Elevation.rail
  /// The gap between the rail's children, and the room above and below all of them.
  public static let columnSpacing = Double(DesignTokens.Space.x6)
  public static let verticalPadding = Double(DesignTokens.Space.x12)
  /// The hairline between the destinations and the usage rings, and the room it keeps around it.
  public static let dividerHeight = 1.0
  public static let dividerPadding = Double(DesignTokens.Space.x2)

  /// What the rail holds besides its list: the room above and below, the divider and `ringCount`
  /// usage rings when there are any, the gear, and the gaps between the children.
  public static func fixedHeight(ringCount: Int) -> Double {
    let rings = Double(ringCount) * Double(DesignTokens.UsageRing.height)
    let divider = ringCount > 0 ? dividerHeight + 2 * dividerPadding : 0
    let children = 2 + ringCount + (ringCount > 0 ? 1 : 0)
    return 2 * verticalPadding + divider + rings + Double(DesignTokens.Layout.railButtonSize)
      + Double(children - 1) * columnSpacing
  }

  /// The rail's floor: its fixed part, and a list of one whole item under the room for the
  /// active item's shadow. A window whose pane area is shorter would draw the list over the
  /// rings or push the gear past the window's edge.
  public static func minimumHeight(ringCount: Int) -> Double {
    fixedHeight(ringCount: ringCount) + shadowReach(of: activeElevation)
      + Double(DesignTokens.Layout.railButtonSize) + columnSpacing
  }
}
