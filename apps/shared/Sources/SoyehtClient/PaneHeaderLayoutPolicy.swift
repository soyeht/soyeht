import Foundation

public enum PaneHeaderActionPlacement: Equatable, Sendable {
  case inline
  case menu
}

public struct PaneHeaderLayoutPlan: Equatable, Sendable {
  public var actionPlacement: PaneHeaderActionPlacement
  /// The room the activity line gets, or nil when the header drops it.
  public var summaryMaximumWidth: Double?
  /// False only when the header cannot hold the title and the status word whole.
  public var showsStatus: Bool
  /// False when the header drops the activity line (or the terminal's folder).
  public var showsSummary: Bool

  public init(
    actionPlacement: PaneHeaderActionPlacement,
    summaryMaximumWidth: Double?,
    showsStatus: Bool = true,
    showsSummary: Bool = true
  ) {
    self.actionPlacement = actionPlacement
    self.summaryMaximumWidth = summaryMaximumWidth
    self.showsStatus = showsStatus
    self.showsSummary = showsSummary
  }
}

public struct PaneHeaderLayoutMetrics: Equatable, Sendable {
  public var horizontalPadding: Double
  public var spacing: Double
  public var stateDotWidth: Double
  public var readableTitleWidth: Double
  public var summaryWidth: Double
  public var statusWidth: Double
  public var actionWidth: Double
  /// The room of the permission mode chip an agent pane's header keeps.
  public var modeWidth: Double
  /// What an optional summary (a terminal's folder) asks for to be drawn at all, when that is
  /// less than the activity line's `summaryWidth`: a folder name is short and clips at its head.
  public var optionalSummaryWidth: Double

  public init(
    horizontalPadding: Double, spacing: Double, stateDotWidth: Double,
    readableTitleWidth: Double, summaryWidth: Double, statusWidth: Double,
    actionWidth: Double, modeWidth: Double = 0, optionalSummaryWidth: Double? = nil
  ) {
    self.optionalSummaryWidth = optionalSummaryWidth ?? summaryWidth
    self.horizontalPadding = horizontalPadding
    self.spacing = spacing
    self.stateDotWidth = stateDotWidth
    self.readableTitleWidth = readableTitleWidth
    self.summaryWidth = summaryWidth
    self.statusWidth = statusWidth
    self.actionWidth = actionWidth
    self.modeWidth = modeWidth
  }
}

/// What a pane header keeps when its width runs out, in the order it gives things up:
/// 1. the actions fold into one menu;
/// 2. the activity line is dropped, once it would get less than its minimum;
/// 3. the status word is dropped.
/// The dot, the title (truncated with an ellipsis, never below its readable width), the menu and
/// the permission mode chip always stay (what the agent may do without asking is never folded
/// away), and the status word is never truncated: it is the shortest text and the one that asks
/// for the person.
/// A summary that is optional (a terminal's folder) goes first of all: the controls stay inline
/// while the header can hold them, and the folder is dropped when it would not get its room.
public struct PaneHeaderLayoutPolicy: Equatable, Sendable {
  public var metrics: PaneHeaderLayoutMetrics

  public init(metrics: PaneHeaderLayoutMetrics) {
    self.metrics = metrics
  }

  public func plan(
    availableWidth: Double, actionCount: Int, hasSummary: Bool, hasStatus: Bool,
    summaryIsOptional: Bool = false, hasMode: Bool = false
  ) -> PaneHeaderLayoutPlan {
    if hasSummary, summaryIsOptional {
      let bare = requiredWidth(
        actionCount: actionCount, includesSummary: false, includesStatus: hasStatus,
        includesMode: hasMode)
      if availableWidth >= bare {
        let full = requiredWidth(
          actionCount: actionCount, includesSummary: true, includesStatus: hasStatus,
          includesMode: hasMode, summaryWidth: metrics.optionalSummaryWidth)
        return PaneHeaderLayoutPlan(
          actionPlacement: .inline, summaryMaximumWidth: nil, showsSummary: availableWidth >= full)
      }
    }
    let inlineWidth = requiredWidth(
      actionCount: actionCount, includesSummary: hasSummary, includesStatus: hasStatus,
      includesMode: hasMode)
    if availableWidth >= inlineWidth {
      return PaneHeaderLayoutPlan(actionPlacement: .inline, summaryMaximumWidth: nil)
    }

    let compactWithSummary = requiredWidth(
      actionCount: 1, includesSummary: hasSummary, includesStatus: hasStatus,
      includesMode: hasMode)
    let compact = requiredWidth(
      actionCount: 1, includesSummary: false, includesStatus: hasStatus, includesMode: hasMode)
    return PaneHeaderLayoutPlan(
      actionPlacement: .menu,
      summaryMaximumWidth: hasSummary && availableWidth >= compactWithSummary
        ? metrics.summaryWidth : nil,
      showsStatus: !hasStatus || availableWidth >= compact,
      showsSummary: hasSummary && availableWidth >= compactWithSummary)
  }

  public func requiredWidth(
    actionCount: Int, includesSummary: Bool, includesStatus: Bool, includesMode: Bool = false,
    summaryWidth: Double? = nil
  ) -> Double {
    let fixedItemWidths =
      metrics.stateDotWidth + metrics.readableTitleWidth
      + (includesStatus ? metrics.statusWidth : 0)
      + Double(actionCount) * metrics.actionWidth
      + (includesSummary ? summaryWidth ?? metrics.summaryWidth : 0)
      + (includesMode ? metrics.modeWidth : 0)
    let itemCount =
      2 + actionCount + (includesSummary ? 1 : 0) + (includesStatus ? 1 : 0)
      + (includesMode ? 1 : 0)
    return metrics.horizontalPadding + fixedItemWidths
      + Double(max(0, itemCount - 1)) * metrics.spacing
  }
}
