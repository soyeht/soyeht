import Testing

@testable import SoyehtClient

let headerPolicy = PaneHeaderLayoutPolicy(
  metrics: PaneHeaderLayoutMetrics(
    horizontalPadding: 24, spacing: 7, stateDotWidth: 7,
    readableTitleWidth: 56, summaryWidth: 72, statusWidth: 84,
    actionWidth: 24))

@Test func agentFloorKeepsReadableTextAndMovesActionsIntoMenu() {
  let plan = headerPolicy.plan(
    availableWidth: 320, actionCount: 6, hasSummary: true, hasStatus: true)

  #expect(plan.actionPlacement == .menu)
  #expect(plan.summaryMaximumWidth == 72)
}

@Test func summaryYieldsBeforeTitleStatusOrActionMenu() {
  let compactWithSummary = headerPolicy.requiredWidth(
    actionCount: 1, includesSummary: true, includesStatus: true)
  let plan = headerPolicy.plan(
    availableWidth: compactWithSummary - 1, actionCount: 6, hasSummary: true,
    hasStatus: true)

  #expect(plan.actionPlacement == .menu)
  #expect(plan.summaryMaximumWidth == nil)
}

@Test func roomyHeadersKeepTheirActionsInline() {
  let threshold = headerPolicy.requiredWidth(
    actionCount: 6, includesSummary: true, includesStatus: true)

  #expect(
    headerPolicy.plan(
      availableWidth: threshold, actionCount: 6, hasSummary: true, hasStatus: true
    ).actionPlacement == .inline)
  #expect(
    headerPolicy.plan(
      availableWidth: threshold - 1, actionCount: 6, hasSummary: true, hasStatus: true
    ).actionPlacement == .menu)
}

@Test func aTerminalsFolderGivesWayBeforeAnyControlFolds() {
  let bare = headerPolicy.requiredWidth(
    actionCount: 3, includesSummary: false, includesStatus: false)
  let full = headerPolicy.requiredWidth(
    actionCount: 3, includesSummary: true, includesStatus: false)
  func plan(_ width: Double) -> PaneHeaderLayoutPlan {
    headerPolicy.plan(
      availableWidth: width, actionCount: 3, hasSummary: true, hasStatus: false,
      summaryIsOptional: true)
  }

  // Room for the controls and the folder: both.
  #expect(plan(full).actionPlacement == .inline)
  #expect(plan(full).showsSummary)
  // Room for the controls only: the folder is dropped, the split and close stay.
  #expect(plan(full - 1).actionPlacement == .inline)
  #expect(!plan(full - 1).showsSummary)
  #expect(plan(bare).actionPlacement == .inline)
  // Only when even the controls do not fit do they fold into the one menu.
  #expect(plan(bare - 1).actionPlacement == .menu)
  // An agent's ticker is not optional: the controls fold first and the ticker stays beside the menu.
  let agent = headerPolicy.plan(
    availableWidth: full - 1, actionCount: 3, hasSummary: true, hasStatus: false)
  #expect(agent.actionPlacement == .menu)
  #expect(agent.showsSummary)
}

@Test func aTerminalAtTheFloorWidthKeepsSplitAndCloseInline() {
  // The header the Mac draws, with the accepted font metrics: the narrowest terminal is the one
  // the controls must stay inline in, so the folder is what goes.
  let floor = PaneLayoutFloorFormula.surfaceFloors(fonts: acceptedFontMetrics)[.terminal]
  let policy = PaneHeaderLayoutPolicy(
    metrics: PaneHeaderLayoutMetrics(
      horizontalPadding: 2 * 12, spacing: 7,
      stateDotWidth: PaneLayoutContentMetrics.genericPaneHeaderStateDotWidth,
      readableTitleWidth: PaneLayoutContentMetrics.genericPaneHeaderReadableTitleCharacters
        * acceptedFontMetrics.agent.characterWidth,
      summaryWidth: 160, statusWidth: 0,
      actionWidth: PaneLayoutContentMetrics.genericPaneHeaderActionWidth))
  let available =
    (floor?.width ?? 0) - 2 * PaneLayoutContentMetrics.paneCardInset
    - policy.metrics.horizontalPadding
  let plan = policy.plan(
    availableWidth: available, actionCount: 3, hasSummary: true, hasStatus: false,
    summaryIsOptional: true)
  #expect(plan.actionPlacement == .inline)
  #expect(!plan.showsSummary)
}

@Test func aTerminalsFolderIsDrawnOnceItsOwnShortBudgetFitsNotTheActivityLines() {
  let policy = PaneHeaderLayoutPolicy(
    metrics: PaneHeaderLayoutMetrics(
      horizontalPadding: 24, spacing: 7, stateDotWidth: 8, readableTitleWidth: 56,
      summaryWidth: 230, statusWidth: 0, actionWidth: 24, optionalSummaryWidth: 84))
  let bare = policy.requiredWidth(actionCount: 3, includesSummary: false, includesStatus: false)
  // The folder and one more gap: the least width that draws it, far below the activity line's.
  let withFolder = bare + 84 + 7
  func plan(_ width: Double) -> PaneHeaderLayoutPlan {
    policy.plan(
      availableWidth: width, actionCount: 3, hasSummary: true, hasStatus: false,
      summaryIsOptional: true)
  }
  #expect(plan(withFolder).showsSummary)
  #expect(plan(withFolder).actionPlacement == .inline)
  #expect(!plan(withFolder - 1).showsSummary)
  #expect(plan(withFolder - 1).actionPlacement == .inline)
  #expect(
    withFolder < policy.requiredWidth(actionCount: 3, includesSummary: true, includesStatus: false))
}
