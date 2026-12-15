import SwiftUI

/// The vertical layout of an agent conversation: the transcript, the rows that wait for the
/// person, the composer, and any rows under it, in that order.
///
/// The transcript is the elastic part. The composer and the rows under it keep their own height,
/// whatever the pane is: a pane too short for everything is not allowed to push the composer out.
/// The rows that wait (a request for permission, a question, a sign-in) take the room the composer
/// leaves, up to what they need, and scroll inside it when the pane is shorter than that; the
/// transcript gets what is left. Asked for a height, the layout reports at least what the composer
/// and its rows need, which is what a pane's floor must hold (`PaneContentFloorTests`).
///
/// It expects the transcript first and the waiting rows second, always present (an empty row has
/// no height), and the rest after them.
struct AgentConversationLayout: Layout {
  private func ideal(_ view: LayoutSubview, width: CGFloat) -> CGFloat {
    view.sizeThatFits(ProposedViewSize(width: width, height: nil)).height
  }

  private func fixedHeight(_ subviews: Subviews, width: CGFloat) -> CGFloat {
    subviews.dropFirst(2).reduce(0) { $0 + ideal($1, width: width) }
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
    return CGSize(width: width, height: max(height, fixed))
  }

  func placeSubviews(
    in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()
  ) {
    guard subviews.count >= 3 else { return }
    let width = bounds.width
    let fixed = fixedHeight(subviews, width: width)
    let room = max(0, bounds.height - fixed)
    let waiting = min(ideal(subviews[1], width: width), room)
    let transcript = room - waiting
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
