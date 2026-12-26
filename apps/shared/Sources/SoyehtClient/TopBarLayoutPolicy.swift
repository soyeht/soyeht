import Foundation
import SoyehtTheme

/// The top bar's parts that do not depend on what it says: its controls and gaps, and the least
/// each part keeps. A width that depends on a font is measured by the client and handed in.
public struct TopBarLayoutMetrics: Equatable, Sendable {
  /// A square control: the app bar toggle, "+", Needs You and the trust chip without its word.
  public var controlWidth: Double
  /// "+N", the list of the workspaces the strip hides.
  public var overflowWidth: Double
  /// The gap between two parts of the bar, as designed and tightened.
  public var spacing: Double
  public var tightSpacing: Double
  /// The room the tab strip keeps on each side of its tabs, as designed and tightened.
  public var stripSideRoom: Double
  public var tightStripSideRoom: Double
  /// The width of one of the strip's edge fades with its chevron, and of the fade alone.
  public var stripEdgeWidth: Double
  public var softStripEdgeWidth: Double
  /// The machine switcher without its name, and the least its name keeps before the ellipsis.
  public var machineChromeWidth: Double
  public var machineNameMinimumWidth: Double
  /// A workspace tab without its title (face, attention badge, close and padding), the least its
  /// title keeps before the ellipsis, and the widest a tab is.
  public var tabChromeWidth: Double
  public var tabTitleMinimumWidth: Double
  public var tabMaximumWidth: Double
  /// The dot that stands for "Reconnecting".
  public var reconnectingDotWidth: Double

  /// The width of the button on each edge fade of the tab strip; the fade is twice as wide.
  public static let stripFadeWidth = Double(DesignTokens.Space.x18)

  /// How far a tab's shadow reaches: the room the strip keeps around its tabs.
  public static let tabShadowReach: Double = {
    let elevation = DesignTokens.Elevation.pill
    return Double(
      max(
        elevation.lightOffset + elevation.lightBlur, elevation.darkOffset + elevation.darkBlur))
  }()

  /// The Mac's bar, from the design tokens. Only the width of a "0" in the bar's bold face, at the
  /// size of a tab's title and at the size of its attention badge, depends on the font: the client
  /// measures those two.
  public static func designed(
    titleDigitWidth: Double, badgeDigitWidth: Double
  ) -> TopBarLayoutMetrics {
    typealias Space = DesignTokens.Space
    typealias Layout = DesignTokens.Layout
    // The switcher's padding, state dot, gaps and chevron (`MachineSwitcher`).
    let machineChrome =
      2 * Space.x12 + Space.x7 + 2 * Space.x6 + DesignTokens.TypeScale.caption + Space.x3
    // A tab's padding, face, attention badge and close (`WorkspaceTab`).
    let tabPadding = 2 * Space.x12 + Space.x8 + Space.x8
    let tabControls = 3 * Space.x6 + DesignTokens.Glyph.tabClose + Space.x1
    let tabChrome = tabPadding + tabControls + Layout.workspaceTabFace
    return TopBarLayoutMetrics(
      controlWidth: Double(Layout.topBarControlHeight),
      overflowWidth: Double(Layout.workspaceOverflowButtonWidth),
      spacing: Double(Space.x10), tightSpacing: Double(Space.x6),
      stripSideRoom: tabShadowReach, tightStripSideRoom: Double(Space.x4),
      stripEdgeWidth: 2 * stripFadeWidth, softStripEdgeWidth: stripFadeWidth,
      machineChromeWidth: Double(machineChrome),
      machineNameMinimumWidth: Double(Layout.topBarMachineNameMinimumWidth),
      tabChromeWidth: Double(tabChrome) + badgeDigitWidth,
      tabTitleMinimumWidth: ceil(
        Double(Layout.workspaceTabTitleMinimumCharacters) * titleDigitWidth),
      tabMaximumWidth: Double(Layout.workspaceTabMaximumWidth),
      reconnectingDotWidth: Double(Space.x7))
  }
}

/// What the top bar has to say right now.
public struct TopBarContent: Equatable, Sendable {
  /// The space before the first control, past the window's traffic lights.
  public var leadingSpace: Double
  /// The whole name of the machine in view.
  public var machineNameWidth: Double
  /// The trust chip with its word; nil when there is no chip.
  public var trustLabelWidth: Double?
  /// The dot and "Reconnecting"; nil while connected.
  public var reconnectingWidth: Double?
  public var workspaceCount: Int

  public init(
    leadingSpace: Double, machineNameWidth: Double, trustLabelWidth: Double?,
    reconnectingWidth: Double?, workspaceCount: Int
  ) {
    self.leadingSpace = leadingSpace
    self.machineNameWidth = machineNameWidth
    self.trustLabelWidth = trustLabelWidth
    self.reconnectingWidth = reconnectingWidth
    self.workspaceCount = workspaceCount
  }
}

public struct TopBarPlan: Equatable, Sendable {
  public var spacing: Double
  public var stripSideRoom: Double
  public var showsTrustLabel: Bool
  public var showsReconnectingWord: Bool
  /// The width the machine's name is cut to with an ellipsis; nil when the whole name shows.
  public var machineNameWidth: Double?
  /// The width of the fade on each side of the strip that hides tabs, so the strip never ends on a
  /// tab cut hard.
  public var stripEdgeWidth: Double
  /// The fade carries the chevron that pages to the hidden tabs. A strip that cannot hold a tab
  /// with its title at the minimum between two such edges draws the fade alone, one fade width
  /// wide, and leaves "+N" to reach the rest.
  public var showsStripChevrons: Bool
}

/// The top bar in a window too narrow for all of it (`MacPaneLayoutMetrics.minimumWindow`). The
/// tab strip keeps room for one tab whose title is at least the minimum; to make that room, in
/// this order and only as far as needed:
///
/// 1. the gaps between the parts and the strip's side room tighten (nothing is lost);
/// 2. the trust chip becomes its glyph;
/// 3. "Reconnecting" becomes its dot;
/// 4. the machine's name is cut with an ellipsis, down to its minimum.
///
/// The tab's title then truncates to the strip. Nothing wraps, and the window is never narrower
/// than the bar with all of the above given way (`minimumBarWidth`).
public struct TopBarLayoutPolicy: Equatable, Sendable {
  public var metrics: TopBarLayoutMetrics

  public init(metrics: TopBarLayoutMetrics) {
    self.metrics = metrics
  }

  public func plan(barWidth: Double, content: TopBarContent) -> TopBarPlan {
    var plan = TopBarPlan(
      spacing: metrics.spacing, stripSideRoom: metrics.stripSideRoom, showsTrustLabel: true,
      showsReconnectingWord: true, machineNameWidth: nil,
      stripEdgeWidth: metrics.stripEdgeWidth, showsStripChevrons: true)
    func excess() -> Double { requiredWidth(plan, content) - barWidth }
    if excess() > 0 {
      plan.spacing = metrics.tightSpacing
      plan.stripSideRoom = metrics.tightStripSideRoom
    }
    if excess() > 0, content.trustLabelWidth != nil { plan.showsTrustLabel = false }
    if excess() > 0, content.reconnectingWidth != nil { plan.showsReconnectingWord = false }
    let over = excess()
    if over > 0, content.machineNameWidth > metrics.machineNameMinimumWidth {
      plan.machineNameWidth = max(
        metrics.machineNameMinimumWidth, content.machineNameWidth - over)
    }
    let strip = barWidth - requiredWidth(plan, content) + stripRoom(plan, content)
    if strip < 2 * metrics.stripEdgeWidth + stripRoom(plan, content) {
      plan.stripEdgeWidth = metrics.softStripEdgeWidth
      plan.showsStripChevrons = false
    }
    return plan
  }

  /// The narrowest bar that holds, with everything given way, the longest of what the bar can say:
  /// a chip, a lost connection, a machine name and more workspaces than the strip shows.
  public func minimumBarWidth(leadingSpace: Double) -> Double {
    let longest = TopBarContent(
      leadingSpace: leadingSpace, machineNameWidth: metrics.machineNameMinimumWidth,
      trustLabelWidth: metrics.controlWidth, reconnectingWidth: metrics.reconnectingDotWidth,
      workspaceCount: 2)
    return requiredWidth(
      TopBarPlan(
        spacing: metrics.tightSpacing, stripSideRoom: metrics.tightStripSideRoom,
        showsTrustLabel: false, showsReconnectingWord: false, machineNameWidth: nil,
        stripEdgeWidth: metrics.softStripEdgeWidth, showsStripChevrons: false),
      longest)
  }

  /// The widest a tab is in a strip `stripWidth` wide, so one tab shows whole with its title cut
  /// by an ellipsis instead of being cut by the strip. A strip not yet measured does not limit it.
  public func tabMaximumWidth(stripWidth: Double, sideRoom: Double) -> Double {
    guard stripWidth > 0 else { return metrics.tabMaximumWidth }
    return min(metrics.tabMaximumWidth, max(0, stripWidth - 2 * sideRoom))
  }

  /// The least the strip is given: one tab with its title at the minimum.
  private func stripRoom(_ plan: TopBarPlan, _ content: TopBarContent) -> Double {
    guard content.workspaceCount > 0 else { return 0 }
    return 2 * plan.stripSideRoom + metrics.tabChromeWidth + metrics.tabTitleMinimumWidth
  }

  /// The leading space, the toggle, the machine, the strip, "+N", "+", the trust chip, Needs You
  /// and the lost connection, with the gaps between the ones that are there.
  func requiredWidth(_ plan: TopBarPlan, _ content: TopBarContent) -> Double {
    var parts = [
      content.leadingSpace, metrics.controlWidth,
      metrics.machineChromeWidth + (plan.machineNameWidth ?? content.machineNameWidth),
      stripRoom(plan, content), metrics.controlWidth, metrics.controlWidth,
    ]
    if content.workspaceCount > 1 { parts.append(metrics.overflowWidth) }
    if let label = content.trustLabelWidth {
      parts.append(plan.showsTrustLabel ? label : metrics.controlWidth)
    }
    if let reconnecting = content.reconnectingWidth {
      parts.append(plan.showsReconnectingWord ? reconnecting : metrics.reconnectingDotWidth)
    }
    return parts.reduce(0, +) + Double(parts.count - 1) * plan.spacing
  }
}
