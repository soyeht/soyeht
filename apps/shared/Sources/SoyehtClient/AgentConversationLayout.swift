import SwiftUI

/// The vertical layout of an agent conversation: the transcript, the rows that wait for the
/// person, the composer, and any rows under it, in that order.
///
/// The transcript is the elastic part. The composer and the rows under it keep their own height,
/// whatever the pane is: a pane too short for everything is not allowed to push the composer out.
/// The rows that wait (a request for permission, a question, a sign-in) take the room the composer
/// leaves, up to what they need, and scroll inside it when the pane is shorter than that, never
/// below `waitingMinimum`: the room that keeps the request's buttons in view (the rows stay
/// scrolled to their end). The transcript gets what is left.
///
/// That order is for rows that ask for an answer. Rows that are only read (the notice that no
/// output has arrived, the messages that wait) leave the transcript the room of its newest message
/// (`transcriptKeeps`), because the message the person sent stays in sight while the agent works
/// (contract 04, R17). The notice alone is given up whole where only a cut piece of it would fit
/// (`waitingGivesWay`). Asked for a height, the layout
/// reports at least what the composer, its rows and the waiting minimum need, which is what the
/// pane's column keeps for the conversation before it gives any other row up (`AgentPaneFit`).
///
/// It expects the transcript first and the waiting rows second, always present (an empty row has
/// no height), and the rest after them.
struct AgentConversationLayout: Layout {
  /// What the waiting rows keep when the pane is short: a button as tall as a finger presses, the
  /// padding of its card under it and the row spacing, so a request's Allow and Deny are inside
  /// the pane (`PaneContentFloorTests`).
  static let waitingMinimum =
    PaneInteriorMetrics.touchTarget + PaneInteriorMetrics.cardPadding
    + PaneInteriorMetrics.rowSpacing

  /// What shows the end of a message at the end of a transcript: its sender, a line of its text,
  /// the padding of its card and the room under it.
  static let messageRoom =
    lineHeight * (PaneInteriorMetrics.captionPointSize + PaneInteriorMetrics.bodyPointSize)
    + PaneInteriorMetrics.compactSpacing + 2 * PaneInteriorMetrics.cardVerticalPadding
    + PaneInteriorMetrics.stackSpacing
  /// The height of a line of text over its point size, rounded up.
  private static let lineHeight: CGFloat = 1.25

  /// The room the transcript keeps from the waiting rows; none when they ask for an answer.
  var transcriptKeeps: CGFloat = 0
  /// Whether the waiting rows are given up whole when their minimum does not fit beside it.
  var waitingGivesWay = false

  struct Heights: Equatable {
    var transcript: CGFloat
    var waiting: CGFloat
  }

  /// Divides the room above the composer between the transcript and the waiting rows, which want
  /// to be `waiting` tall.
  func split(room: CGFloat, waiting: CGFloat) -> Heights {
    let floor = min(waiting, Self.waitingMinimum)
    let left = room - transcriptKeeps
    if waitingGivesWay && left < floor { return Heights(transcript: max(0, room), waiting: 0) }
    let given = min(waiting, max(left, floor))
    return Heights(transcript: max(0, room - given), waiting: given)
  }

  private func ideal(_ view: LayoutSubview, width: CGFloat) -> CGFloat {
    view.sizeThatFits(ProposedViewSize(width: width, height: nil)).height
  }

  private func fixedHeight(_ subviews: Subviews, width: CGFloat) -> CGFloat {
    subviews.dropFirst(2).reduce(0) { $0 + ideal($1, width: width) }
  }

  /// What the waiting rows cannot go below: their own height when it is less than the minimum.
  private func waitingFloor(_ subviews: Subviews, width: CGFloat) -> CGFloat {
    min(ideal(subviews[1], width: width), Self.waitingMinimum)
  }

  func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
    guard subviews.count >= 3 else { return proposal.replacingUnspecifiedDimensions() }
    let width =
      proposal.width ?? subviews.map { $0.sizeThatFits(.unspecified).width }.max() ?? 0
    let fixed = fixedHeight(subviews, width: width)
    guard let height = proposal.height else {
      return CGSize(
        width: width,
        height: ideal(subviews[0], width: width) + ideal(subviews[1], width: width) + fixed)
    }
    return CGSize(width: width, height: max(height, fixed + waitingFloor(subviews, width: width)))
  }

  func placeSubviews(
    in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()
  ) {
    guard subviews.count >= 3 else { return }
    let width = bounds.width
    let fixed = fixedHeight(subviews, width: width)
    let room = max(0, bounds.height - fixed)
    let heights = split(room: room, waiting: ideal(subviews[1], width: width))
    var y = bounds.minY
    for (index, view) in subviews.enumerated() {
      let height: CGFloat =
        index == 0
        ? heights.transcript : index == 1 ? heights.waiting : ideal(view, width: width)
      view.place(
        at: CGPoint(x: bounds.minX, y: y), anchor: .topLeading,
        proposal: ProposedViewSize(width: width, height: height))
      y += height
    }
  }
}
