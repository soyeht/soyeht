import SwiftUI

/// The width of a cover the window draws inside itself (the palette, Needs You, a request to
/// pair): the one `MacSheetLayoutPolicy` gives its kind in the room it is offered, so its designed
/// width, or the room less the designed margin on each side when that is narrower. It is never
/// wider than the room, so it is never cut on both sides. What is in it follows one rule: a title,
/// a name or a hint on one line is cut at its tail, a path in its middle (it keeps the file's
/// name), a sentence wraps, and buttons, shortcuts and states are never cut.
///
/// A system sheet hangs from the window and reads its size (`MacSheetSurface`); a cover is offered
/// that size by the layout, so it follows a resize with nothing to measure.
public struct MacCoverFit: Layout {
  public var kind: MacSheetKind

  public init(kind: MacSheetKind) {
    self.kind = kind
  }

  public func sizeThatFits(
    proposal: ProposedViewSize, subviews: Subviews, cache: inout Void
  ) -> CGSize {
    let width = width(offered: proposal.width)
    let fitted = subviews.first?.sizeThatFits(
      ProposedViewSize(width: width, height: proposal.height))
    return CGSize(width: width, height: fitted?.height ?? 0)
  }

  public func placeSubviews(
    in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout Void
  ) {
    subviews.first?.place(at: bounds.origin, proposal: ProposedViewSize(bounds.size))
  }

  private func width(offered: CGFloat?) -> CGFloat {
    let room = offered.map { PaneLayoutSize(width: Double($0), height: 0) }
    return CGFloat(MacSheetLayoutPolicy().plan(for: kind, available: room).width)
  }
}

extension View {
  /// Draws a cover of the window as wide as `MacCoverFit` says. Its surface goes inside: it fills
  /// the width (`frame(maxWidth: .infinity)`) before `floatingSurface`.
  public func macCover(_ kind: MacSheetKind) -> some View {
    MacCoverFit(kind: kind) { self }
  }
}
