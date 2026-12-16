import SwiftUI

/// The vertical layout of an agent conversation: the transcript, the rows that wait for the
/// person, the composer, and any rows under it, in that order.
///
/// The transcript is the elastic part. The composer and the rows under it keep their own height,
/// whatever the pane is: a pane too short for everything is not allowed to push the composer out.
/// The rows that wait (a request for permission, a question, a sign-in) take the room the composer
/// leaves, up to what they need, and scroll inside it when the pane is shorter than that, never
/// below `waitingMinimum`: the room that keeps the request's buttons in view (the rows stay
/// scrolled to their end). The transcript gets what is left. Asked for a height, the layout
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
    let waiting = min(
      ideal(subviews[1], width: width), max(room, waitingFloor(subviews, width: width)))
    let transcript = max(0, room - waiting)
    var y = bounds.minY
    for (index, view) in subviews.enumerated() {
      let height: CGFloat =
        index == 0 ? transcript : index == 1 ? waiting : ideal(view, width: width)
      view.place(
        at: CGPoint(x: bounds.minX, y: y), anchor: .topLeading,
        proposal: ProposedViewSize(width: width, height: height))
      y += height
    }
  }
}
