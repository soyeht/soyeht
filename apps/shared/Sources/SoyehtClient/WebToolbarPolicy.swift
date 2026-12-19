/// A control of a web pane's navigation bar that can move into its "…" menu when the pane is too
/// narrow. Back, forward, reload and the address are not here: they are always on the bar.
public enum WebToolbarControl: CaseIterable, Equatable, Sendable {
  case viewport, zoom, find, pick, inspector, screenshot, openExternally
}

/// What a web pane's navigation bar shows at a width: the controls on the bar in their order, the
/// ones in the "…" menu, and whether the pick control keeps its label.
public struct WebToolbarPlan: Equatable, Sendable {
  public var onBar: [WebToolbarControl]
  public var inMenu: [WebToolbarControl]
  public var pickShowsLabel: Bool
  /// Whether the address field has the room to name the local server beside the address.
  public var showsServerLabel: Bool
  /// The room the address field is given: what the bar leaves it.
  public var addressWidth: Double
}

/// The rule of a narrow web pane: the address keeps the room to be read, and the rest of the bar
/// gives way for it. The pick control drops its label first; then the controls leave the bar for
/// the "…" menu, the least used first (`menuOrder`).
public enum WebToolbarPolicy {
  /// The least room the address field is given, with its lock and the start of the address. What
  /// the pane's floor leaves it, with the controls in the "…" menu.
  public static let addressMinimum = Double(DesignTokens.PaneLayout.webAddressMinimum)
  /// The room the address needs to also name the local server.
  static let addressWithServerLabel = Double(DesignTokens.PaneLayout.webAddressWithServerLabel)
  /// The padding at each end of the bar, and the gap between its controls.
  static let sidePadding = Double(DesignTokens.Space.x10)
  static let gap = Double(DesignTokens.Space.x8)
  /// Widths of what the bar draws: a control of one icon, the zoom percentage, the pick control
  /// with and without its label, and the "…" menu. A little more than they measure, so the bar
  /// never draws wider than the plan believes.
  static let iconWidth = Double(DesignTokens.PaneLayout.webBarControlWidth)
  static let zoomWidth = Double(DesignTokens.PaneLayout.webBarZoomWidth)
  static let pickWithLabelWidth = Double(DesignTokens.PaneLayout.webBarPickLabelWidth)
  static let pickIconWidth = Double(DesignTokens.PaneLayout.webBarPickIconWidth)
  /// Back, forward and reload.
  static let alwaysOnBar = 3

  /// The controls that leave the bar first, first first.
  static let menuOrder: [WebToolbarControl] = [
    .openExternally, .inspector, .screenshot, .viewport, .zoom, .find, .pick,
  ]

  static func width(of control: WebToolbarControl, pickShowsLabel: Bool) -> Double {
    switch control {
    case .zoom: zoomWidth
    case .pick: pickShowsLabel ? pickWithLabelWidth : pickIconWidth
    default: iconWidth
    }
  }

  public static func plan(width: Double) -> WebToolbarPlan {
    var onBar = WebToolbarControl.allCases
    var pickShowsLabel = true
    /// What the bar needs for everything but the address field.
    func others() -> Double {
      let controls =
        Double(alwaysOnBar) * iconWidth
        + onBar.reduce(0) { $0 + self.width(of: $1, pickShowsLabel: pickShowsLabel) }
      let menu = onBar.count < WebToolbarControl.allCases.count ? iconWidth : 0
      let cells = alwaysOnBar + 1 + onBar.count + (menu > 0 ? 1 : 0)
      return 2 * sidePadding + controls + menu + gap * Double(cells - 1)
    }
    func room() -> Double { width - others() }
    if room() < addressMinimum { pickShowsLabel = false }
    for control in menuOrder where room() < addressMinimum {
      onBar.removeAll { $0 == control }
    }
    let inMenu = menuOrder.reversed().filter { !onBar.contains($0) }
    return WebToolbarPlan(
      onBar: onBar, inMenu: Array(inMenu), pickShowsLabel: pickShowsLabel,
      showsServerLabel: room() >= addressWithServerLabel, addressWidth: room())
  }
}

/// A part of a web pane's status bar, which keeps to one line.
public enum WebStatusSegment: CaseIterable, Equatable, Sendable {
  case localServer, viewport, console, session
}

/// The rule of a narrow status bar: the segments that fit stay, and the others are dropped, the
/// least useful first, instead of the text wrapping onto a second line.
public enum WebStatusPolicy {
  /// What a character of the bar's small type is given, and the gap between segments.
  static let characterWidth = Double(DesignTokens.PaneLayout.webStatusCharacterWidth)
  static let gap = Double(DesignTokens.Space.x14)
  /// The console icon and the space after it.
  static let consoleIconWidth = Double(DesignTokens.PaneLayout.webStatusIconWidth)

  /// The segments dropped first, first first. The console count is the one worth keeping.
  static let dropOrder: [WebStatusSegment] = [.localServer, .viewport, .session]

  /// The segments to draw in a bar whose room is `width` (the bar's padding already taken off), in
  /// their order; `characters` is the length of each segment's text, and a segment with none is
  /// not drawn. The bar's spacer between the left segments and the console is a cell as well, so
  /// it counts one gap.
  public static func shown(
    width: Double, characters: [WebStatusSegment: Int]
  ) -> [WebStatusSegment] {
    var kept = WebStatusSegment.allCases.filter { (characters[$0] ?? 0) > 0 }
    func needed() -> Double {
      let text = kept.reduce(0) { sum, segment in
        sum + Double(characters[segment] ?? 0) * characterWidth
          + (segment == .console ? consoleIconWidth : 0)
      }
      return text + gap * Double(kept.count)
    }
    for segment in dropOrder where needed() > width { kept.removeAll { $0 == segment } }
    return kept
  }
}
