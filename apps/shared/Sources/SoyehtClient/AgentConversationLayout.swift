import SwiftUI

/// The vertical layout of an agent conversation: the transcript, the notice that the agent is
/// silent, the rows that wait for the person, the composer, and any rows under it, in that order.
///
/// The transcript is the elastic part. The composer and the rows under it keep their own height,
/// whatever the pane is: a pane too short for everything is not allowed to push the composer out.
/// `heights` divides the rest. The rows that wait take what they need and scroll inside less than
/// that, never below `waitingMinimum`: the room that keeps a request's buttons in view (the rows
/// stay scrolled to their end). Rows that ask for an answer come before the transcript; the others
/// (the messages that wait) leave it `messageRoom`, because the message the person sent stays in
/// sight while the agent works (contract 04, R17). The notice comes after both: it is drawn whole,
/// in its one-row form, or not at all, and is never cut. Asked for a height, the layout reports at
/// least what the composer, its rows and the waiting minimum need, which is what the pane's column
/// keeps for the conversation before it gives any other row up (`AgentPaneFit`).
///
/// It expects the transcript, the notice and the waiting rows first, always present (an empty row
/// has no height), and the rest after them. The notice is offered no size at all when it is not
/// drawn, and its smallest form when it is offered no height (`AgentPaneSlotLayout`).
struct AgentConversationLayout: Layout {
  /// What the waiting rows keep when the pane is short: a button as tall as a finger presses, the
  /// padding of its card under it and the row spacing.
  static let waitingMinimum =
    PaneInteriorMetrics.touchTarget + PaneInteriorMetrics.cardPadding
    + PaneInteriorMetrics.rowSpacing

  /// What they keep when one asks for an answer: two lines of buttons, so a request's Allow and
  /// Deny are inside the pane when they do not fit in one line (`PaneContentFloorTests`).
  static let requestMinimum =
    2 * (2 * PaneInteriorMetrics.pillVerticalPadding + PaneInteriorMetrics.bodyPointSize)
    + PaneInteriorMetrics.compactSpacing + PaneInteriorMetrics.cardPadding
    + PaneInteriorMetrics.rowSpacing

  private var minimum: CGFloat { asksForAnswer ? Self.requestMinimum : Self.waitingMinimum }

  /// The room the transcript keeps for its newest message; none when it has no message.
  var messageRoom: CGFloat = 0
  /// Whether a waiting row asks the person for an answer.
  var asksForAnswer = true
  /// Whether the notice holds the only control that stops the turn: it is then never dropped.
  var noticeStays = false

  struct Heights: Equatable {
    var transcript: CGFloat
    var notice: CGFloat
    var waiting: CGFloat
  }

  /// Divides `room`, which is what the composer leaves, between the transcript, the notice (`whole`
  /// or in one `row`) and the waiting rows.
  func heights(room: CGFloat, notice: (whole: CGFloat, row: CGFloat), waiting: CGFloat) -> Heights {
    let kept = (asksForAnswer ? 0 : messageRoom) + (noticeStays ? notice.row : 0)
    let rows = min(waiting, max(room - kept, min(waiting, minimum)))
    let left = room - rows - messageRoom
    let shown =
      if notice.whole <= left {
        notice.whole
      } else if notice.row <= left || noticeStays {
        notice.row
      } else {
        CGFloat(0)
      }
    return Heights(transcript: max(0, room - rows - shown), notice: shown, waiting: rows)
  }

  private func height(_ view: LayoutSubview, width: CGFloat, offered: CGFloat? = nil) -> CGFloat {
    view.sizeThatFits(ProposedViewSize(width: width, height: offered)).height
  }

  private func fixedHeight(_ subviews: Subviews, width: CGFloat) -> CGFloat {
    subviews.dropFirst(3).reduce(0) { $0 + height($1, width: width) }
  }

  /// What the rows above the composer cannot go below: the waiting rows' minimum, or their own
  /// height when it is less, and as much while the notice is all there is.
  private func floor(_ subviews: Subviews, width: CGFloat) -> CGFloat {
    let waiting = min(height(subviews[2], width: width), minimum)
    let row = height(subviews[1], width: width, offered: 0)
    return max(waiting + (noticeStays ? row : 0), row > 0 ? Self.waitingMinimum : 0)
  }

  func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
    guard subviews.count >= 4 else { return proposal.replacingUnspecifiedDimensions() }
    let width =
      proposal.width ?? subviews.map { $0.sizeThatFits(.unspecified).width }.max() ?? 0
    let fixed = fixedHeight(subviews, width: width)
    guard let offered = proposal.height else {
      let above = subviews.prefix(3).reduce(0) { $0 + height($1, width: width) }
      return CGSize(width: width, height: above + fixed)
    }
    return CGSize(width: width, height: max(offered, fixed + floor(subviews, width: width)))
  }

  func placeSubviews(
    in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()
  ) {
    guard subviews.count >= 4 else { return }
    let width = bounds.width
    let given = heights(
      room: max(0, bounds.height - fixedHeight(subviews, width: width)),
      notice: (
        height(subviews[1], width: width), height(subviews[1], width: width, offered: 0)
      ),
      waiting: height(subviews[2], width: width))
    let above = [given.transcript, given.notice, given.waiting]
    var y = bounds.minY
    for (index, view) in subviews.enumerated() {
      let tall = index < above.count ? above[index] : height(view, width: width)
      let dropped = index == 1 && tall == 0
      view.place(
        at: CGPoint(x: bounds.minX, y: y), anchor: .topLeading,
        proposal: dropped ? .zero : ProposedViewSize(width: width, height: tall))
      y += tall
    }
  }
}
