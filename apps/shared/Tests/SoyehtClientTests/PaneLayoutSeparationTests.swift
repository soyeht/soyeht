import Testing

@testable import SoyehtClient

/// However many panes a workspace holds and however big the window is, no two panes the layout
/// presents overlap, every pane has at least its floor, and two neighbours are a whole gap apart:
/// the gap holds the halo of the shells (`PaneLayoutSpacing`). A pane drawn past its slot is a bug
/// of the view (`PaneShellSlotTests`, `PaneContentFloorTests`); this is the layout's side.
@Suite struct PaneLayoutSeparationTests {
  static let mixes: [[PaneLayoutKind]] = [
    [.agent, .agent, .terminal],  // the chief, a reviewer and a terminal
    [.agent, .terminal, .web],
    [.editor, .agent, .terminal],
    [.terminal, .terminal, .terminal, .terminal],
    [.agent, .agent, .agent, .agent, .agent],
    [.web, .agent, .terminal, .editor],
    [.text, .agent, .terminal],
    [.presentation, .agent],
    [.screenplay, .agent, .terminal],
    [.editor, .web, .agent, .agent, .terminal],
  ]

  /// Two rectangles are apart when one ends a gap before the other starts, on some axis.
  private func apart(_ one: PaneLayoutRect, _ other: PaneLayoutRect, gap: Double) -> Bool {
    let epsilon = 1e-6
    return one.origin.x + one.size.width + gap <= other.origin.x + epsilon
      || other.origin.x + other.size.width + gap <= one.origin.x + epsilon
      || one.origin.y + one.size.height + gap <= other.origin.y + epsilon
      || other.origin.y + other.size.height + gap <= one.origin.y + epsilon
  }

  /// The presentation of `tree` in a viewport, checked for the separation of its panes.
  private func check(
    _ tree: PaneLayoutTree, viewport: PaneLayoutSize, label: String
  ) throws {
    let sizing = PaneLayoutFixture.sizing
    let fit = try PaneLayoutFit.layout(tree: tree, viewport: viewport, sizing: sizing)
    let gap = PaneLayoutSpacing.paneGap
    let leaves = fit.tree.leavesInCanonicalOrder.filter {
      fit.plan.paneRects[$0.paneId] != nil
    }
    for leaf in leaves {
      let rect = try #require(fit.plan.paneRects[leaf.paneId], "\(label)")
      let floor = try fit.sizing.floor(for: leaf)
      #expect(
        rect.size.width >= floor.width && rect.size.height >= floor.height,
        "\(label): \(leaf.paneId) is \(rect.size) under its floor \(floor)")
    }
    // The panes of a tab group share one area; the group is one rectangle.
    var seen: [PaneLayoutRect] = []
    for leaf in leaves {
      let rect = try #require(fit.plan.paneRects[leaf.paneId])
      if seen.contains(rect) { continue }
      for other in seen {
        #expect(
          apart(rect, other, gap: gap),
          "\(label): \(leaf.paneId) \(rect) is closer than \(gap) to \(other)")
      }
      seen.append(rect)
    }
  }

  @Test(arguments: mixes)
  func panesAreAGapApartAtEveryWindowSize(mix: [PaneLayoutKind]) throws {
    let stored = try PaneLayoutFixture.workspace(mix)
    let units = stored.paneIdsInCanonicalOrder.count
    // The same panes in one column, as the owner stacks them.
    let column = PaneLayoutTree.split(
      PaneLayoutSplit(
        axis: .vertical,
        children: stored.leavesInCanonicalOrder.map {
          PaneLayoutBranch(weight: 1, tree: .leaf($0))
        }))
    for width in stride(from: 400.0, through: 2400.0, by: 160.0) {
      for height in stride(from: 375.0, through: 2000.0, by: 61.0) {
        let viewport = PaneLayoutSize(width: width, height: height)
        try check(stored, viewport: viewport, label: "\(mix) stored \(units) \(width)x\(height)")
        try check(column, viewport: viewport, label: "\(mix) column \(width)x\(height)")
      }
    }
  }

  /// The owner's case: the chief, an agent and a terminal in a column, in a 1024 by 1152 pt window.
  @Test func aColumnOfThreePanesInA1152PointWindowKeepsTheGaps() throws {
    let kinds: [PaneLayoutKind] = [.agent, .agent, .terminal]
    let tree = PaneLayoutTree.split(
      PaneLayoutSplit(
        axis: .vertical,
        children: try PaneLayoutFixture.workspace(kinds).leavesInCanonicalOrder.map {
          PaneLayoutBranch(weight: 1, tree: .leaf($0))
        }))
    let window = PaneLayoutFixture.window(
      largestWidth: PaneLayoutFixture.floors.values.map(\.width).max() ?? 0)
    let viewport = window.paneViewport(
      window: PaneLayoutSize(width: 1024, height: 1152), railOpen: false)
    let fit = try PaneLayoutFit.layout(
      tree: tree, viewport: viewport, sizing: PaneLayoutFixture.sizing)
    #expect(fit.keepsArrangement, "three panes stack in a 1152 pt window")
    let rects = try tree.leavesInCanonicalOrder.map {
      try #require(fit.plan.paneRects[$0.paneId])
    }
    for (above, below) in zip(rects, rects.dropFirst()) {
      let space = below.origin.y - (above.origin.y + above.size.height)
      #expect(space >= PaneLayoutSpacing.paneGap, "\(space) between two panes")
    }
  }
}
