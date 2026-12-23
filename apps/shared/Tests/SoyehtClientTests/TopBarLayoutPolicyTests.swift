import SoyehtTheme
import Testing

@testable import SoyehtClient

/// The Mac's bar, with the "0" of its bundled bold face at the two sizes as
/// `MacPaneLayoutMetrics.textWidth` rounds it.
private let metrics = TopBarLayoutMetrics.designed(titleDigitWidth: 8, badgeDigitWidth: 6)
private let policy = TopBarLayoutPolicy(metrics: metrics)

private func content(
  machine: Double = 55, trust: Double? = 83, reconnecting: Double? = nil, workspaces: Int = 2
) -> TopBarContent {
  TopBarContent(
    leadingSpace: 52, machineNameWidth: machine, trustLabelWidth: trust,
    reconnectingWidth: reconnecting, workspaceCount: workspaces)
}

private let longest = content(machine: 180, reconnecting: 85, workspaces: 5)

private func partsAreAsDesigned(_ plan: TopBarPlan) -> Bool {
  plan.spacing == 10 && plan.stripSideRoom == 16 && plan.showsTrustLabel
    && plan.showsReconnectingWord && plan.machineNameWidth == nil
}

/// The strip's width under `plan`: what the other parts leave of the bar.
private func stripWidth(_ plan: TopBarPlan, _ content: TopBarContent, bar: Double) -> Double {
  let reserved = 2 * plan.stripSideRoom + metrics.tabChromeWidth + metrics.tabTitleMinimumWidth
  return bar - policy.requiredWidth(plan, content) + reserved
}

/// The default window (1440) and half of a 1440 and a 1512 point screen: every part of the bar is
/// as designed.
@Test(arguments: [1440.0, 756, 720])
func nothingInTheTopBarGivesWayAtTheDefaultAndHalfScreenWidths(window: Double) {
  let bar = window - 2 * PaneLayoutSpacing.outerMargin
  #expect(partsAreAsDesigned(policy.plan(barWidth: bar, content: content())))
}

@Test func theTopBarGivesWayInOneOrderAndOnlyAsFarAsItMust() {
  let minimum = policy.minimumBarWidth(leadingSpace: 52)
  var reached: Set<Int> = []
  for bar in stride(from: 1000.0, through: minimum, by: -1) {
    let plan = policy.plan(barWidth: bar, content: longest)
    let tight = plan.spacing == 6
    let cut = plan.machineNameWidth != nil
    #expect(plan.stripSideRoom == (tight ? 4 : 16), "\(bar)")
    // Each step is taken only after the ones before it.
    #expect(plan.showsTrustLabel || tight, "\(bar)")
    #expect(plan.showsReconnectingWord || !plan.showsTrustLabel, "\(bar)")
    #expect(!cut || !plan.showsReconnectingWord, "\(bar)")
    // Everything fits: the strip still holds a tab with its title at the minimum.
    #expect(policy.requiredWidth(plan, longest) <= bar + 0.001, "\(bar)")
    if let name = plan.machineNameWidth { #expect(name >= 40, "\(bar)") }
    reached.insert(
      [tight, !plan.showsTrustLabel, !plan.showsReconnectingWord, cut].filter { $0 }.count)
  }
  #expect(reached == [0, 1, 2, 3, 4])
}

@Test func theNarrowestBarKeepsTheMachinesNameAndATabReadable() {
  let minimum = policy.minimumBarWidth(leadingSpace: 52)
  #expect(minimum == 544)
  let plan = policy.plan(barWidth: minimum, content: longest)
  #expect(plan.machineNameWidth == 40)
  #expect(!plan.showsTrustLabel && !plan.showsReconnectingWord)
  let strip = stripWidth(plan, longest, bar: minimum)
  let tab = policy.tabMaximumWidth(stripWidth: strip, sideRoom: plan.stripSideRoom)
  #expect(tab - metrics.tabChromeWidth >= metrics.tabTitleMinimumWidth)
  // One point less and it no longer fits: the minimum is what the bar needs, not more.
  let narrower = policy.plan(barWidth: minimum - 1, content: longest)
  #expect(policy.requiredWidth(narrower, longest) > minimum - 1)
}

@Test func partsThatAreNotThereAskForNoRoomAndAShortNameIsNeverCut() {
  let quiet = content(machine: 30, trust: nil, workspaces: 1)
  for bar in stride(from: 900.0, through: 300, by: -1) {
    let plan = policy.plan(barWidth: bar, content: quiet)
    #expect(plan.showsTrustLabel && plan.showsReconnectingWord)
    #expect(plan.machineNameWidth == nil)
  }
  // The leading space, the toggle, the machine, the strip, "+" and Needs You, and five gaps.
  #expect(policy.requiredWidth(policy.plan(barWidth: 900, content: quiet), quiet) == 475)
}

@Test func aTabTruncatesToANarrowStripAndKeepsItsWidestInAWideOne() {
  #expect(policy.tabMaximumWidth(stripWidth: 158, sideRoom: 4) == 150)
  #expect(policy.tabMaximumWidth(stripWidth: 600, sideRoom: 16) == 216)
  // Not measured yet.
  #expect(policy.tabMaximumWidth(stripWidth: 0, sideRoom: 16) == 216)
}

/// The strip's edges carry their chevrons only where a tab with a readable title fits between them,
/// at every width, also where no part of the bar has given way yet. Elsewhere a fade alone, half as
/// wide, stays: the strip never ends on a tab cut hard.
@Test func theStripsChevronsAreDrawnOnlyWhereATabFitsBetweenThem() {
  let few = content()
  for bar in stride(from: 1000.0, through: policy.minimumBarWidth(leadingSpace: 52), by: -1) {
    let plan = policy.plan(barWidth: bar, content: few)
    let holdsATabBetweenTheEdges =
      stripWidth(plan, few, bar: bar) >= 72 + 2 * plan.stripSideRoom + 150
    #expect(plan.showsStripChevrons == holdsATabBetweenTheEdges, "\(bar)")
    #expect(plan.stripEdgeWidth == (holdsATabBetweenTheEdges ? 36 : 18), "\(bar)")
  }
  let margins = 2 * PaneLayoutSpacing.outerMargin
  #expect(policy.plan(barWidth: 767 - margins, content: few).showsStripChevrons)
  let below = policy.plan(barWidth: 766 - margins, content: few)
  #expect(!below.showsStripChevrons && below.stripEdgeWidth == 18 && partsAreAsDesigned(below))
}

@Test func theWindowIsNeverNarrowerThanTheTopBar() {
  var window = PaneLayoutFixture.window(largestWidth: 342)
  let panes = window.minimumWindowWidth
  window.topBarMinimumWidth = policy.minimumBarWidth(leadingSpace: 52)
  #expect(window.minimumWindowWidth == 544 + 2 * PaneLayoutSpacing.outerMargin)
  #expect(window.minimumWindowWidth > panes)
  #expect(window.horizontalInset(windowWidth: window.minimumWindowWidth) == 24)
  #expect(!window.railOverlays(windowWidth: window.minimumWindowWidth))
  window.topBarMinimumWidth = 100
  #expect(window.minimumWindowWidth == panes)
}
