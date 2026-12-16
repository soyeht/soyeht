import SwiftUI

/// The rows of an agent pane's column, which the layout tells apart by their slot.
enum AgentPaneSlot: Hashable {
  case task, banner, stage, controls, conversation
}

struct AgentPaneSlotKey: LayoutValueKey {
  static let defaultValue = AgentPaneSlot.conversation
}

/// One row as the layout measures it: the height it likes, and the least it can be given.
struct AgentPaneRow: Equatable {
  let slot: AgentPaneSlot
  let ideal: CGFloat
  let minimum: CGFloat
}

/// Which rows of an agent pane's column are shown, and how tall, in a body of a given height. It
/// is a plain function of the heights, so the rule that says what gives way is tested without a
/// view, and the view that uses it is tested against the floor (`PaneContentFloorTests`).
enum AgentPaneFit {
  /// The rows a short pane gives up, first first. The stage is the picture; the controls come
  /// next, then the task row and the banner. The conversation is not on the list: its minimum is
  /// the composer, the rows under it and the room for the buttons of a request that waits.
  /// The room the stage never takes from the transcript: the stage grows beyond its collapsed
  /// height only with room left after the conversation has its minimum and this much more. It is
  /// the transcript a pane at its floor is promised (`PaneLayoutFloorFormula`), so a taller pane
  /// shows its picture without the transcript getting less than a pane at its floor has.
  static let transcriptKept = CGFloat(PaneLayoutContentMetrics.agentTranscriptFixtureHeight)

  static let giveUpOrder: [AgentPaneSlot] = [.stage, .controls, .task, .banner]

  /// The height of each row that is shown. A row that is given up is not in the result.
  ///
  /// `available` is the body's height and `spacing` the gap between shown rows. The stage is the
  /// only row that is elastic, between its `minimum` and its `ideal`: it grows only with the room
  /// left after the conversation has its `minimum` and `comfortable` (`transcriptKept`) more.
  /// The conversation takes the rest.
  static func heights(
    rows: [AgentPaneRow], available: CGFloat, spacing: CGFloat, comfortable: CGFloat
  ) -> [AgentPaneSlot: CGFloat] {
    var kept = rows.filter { $0.slot == .conversation || $0.ideal > 0 }
    func needed(_ rows: [AgentPaneRow]) -> CGFloat {
      rows.reduce(0) { $0 + $1.minimum } + spacing * CGFloat(max(0, rows.count - 1))
    }
    for slot in giveUpOrder where needed(kept) > available {
      kept.removeAll { $0.slot == slot }
    }
    let spare = max(0, available - needed(kept) - comfortable)
    var heights: [AgentPaneSlot: CGFloat] = [:]
    for row in kept where row.slot != .conversation {
      heights[row.slot] = row.slot == .stage ? min(row.ideal, row.minimum + spare) : row.ideal
    }
    let others = heights.values.reduce(0, +) + spacing * CGFloat(max(0, kept.count - 1))
    let conversation = kept.first { $0.slot == .conversation }?.minimum ?? 0
    heights[.conversation] = max(conversation, available - others)
    return heights
  }
}

/// The layout of `AgentPaneColumn`: its rows top to bottom, with what `AgentPaneFit` decides.
/// It reports the size it is offered, never more: a column whose rows need more than the pane has
/// gives rows up, it does not grow the pane's card past its slot.
struct AgentPaneLayout: Layout {
  private func rows(_ subviews: Subviews, width: CGFloat) -> [AgentPaneRow] {
    subviews.map { view in
      let slot = view[AgentPaneSlotKey.self]
      let ideal = view.sizeThatFits(ProposedViewSize(width: width, height: nil)).height
      let shortest = view.sizeThatFits(ProposedViewSize(width: width, height: 0)).height
      return AgentPaneRow(
        slot: slot, ideal: ideal,
        minimum: slot == .stage || slot == .conversation ? min(ideal, shortest) : ideal)
    }
  }

  func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
    let width = proposal.width ?? subviews.map { $0.sizeThatFits(.unspecified).width }.max() ?? 0
    if let height = proposal.height { return CGSize(width: width, height: height) }
    let shown = rows(subviews, width: width).filter { $0.ideal > 0 }
    let spacing = PaneLayoutContentMetrics.agentBodySpacing
    return CGSize(
      width: width,
      height: shown.reduce(0) { $0 + $1.ideal } + spacing * CGFloat(max(0, shown.count - 1)))
  }

  func placeSubviews(
    in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()
  ) {
    let spacing = PaneLayoutContentMetrics.agentBodySpacing
    let heights = AgentPaneFit.heights(
      rows: rows(subviews, width: bounds.width), available: bounds.height, spacing: spacing,
      comfortable: AgentPaneFit.transcriptKept)
    var y = bounds.minY
    for view in subviews {
      let height = heights[view[AgentPaneSlotKey.self]]
      // A row that is given up is offered no room at all, and its slot shows nothing then.
      view.place(
        at: CGPoint(x: bounds.midX, y: y), anchor: .top,
        proposal: height.map { ProposedViewSize(width: bounds.width, height: $0) } ?? .zero)
      if let height, height > 0 { y += height + spacing }
    }
  }
}

/// The slot of one row: the row's view, drawn at the size the column's layout asks for. A row the
/// column gives up is offered no width and no height, and the slot then has no size and clips what
/// it holds, so a view with a height of its own (a fixed frame) is not drawn past it.
struct AgentPaneSlotLayout: Layout {
  func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
    guard let view = subviews.first, proposal != .zero else { return .zero }
    return view.sizeThatFits(proposal)
  }

  func placeSubviews(
    in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()
  ) {
    subviews.first?.place(at: bounds.origin, anchor: .topLeading, proposal: proposal)
  }
}
