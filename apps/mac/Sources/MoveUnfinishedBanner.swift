import SoyehtClient
import SoyehtProtocol
import SwiftUI

/// "A move to {machine} didn't finish." (contract 26, section 10.5), with what the person can do and,
/// while the machine in view does not answer, that it does not. The words, the choice of the move and
/// its buttons are `MoveOpenMoves`; this draws them.
struct MoveUnfinishedBanner: View {
  let banner: MoveBanner
  let choose: (MoveAction) -> Void

  var body: some View {
    HStack(spacing: MacTheme.Space.x12) {
      VStack(alignment: .leading, spacing: MacTheme.Space.x4) {
        Text(verbatim: banner.move.text).foregroundStyle(MacTheme.ink).lineLimit(2)
        if let note = banner.note {
          Text(verbatim: note).foregroundStyle(MacTheme.secondary).lineLimit(2)
            .accessibilityIdentifier("move-unfinished-note")
        }
      }
      .font(MacTheme.ui(MacTheme.TypeScale.caption))
      if banner.actions.contains(.finish) {
        Button(MoveAction.finish.title) { choose(.finish) }
          .buttonStyle(.floatingPrimary)
          .accessibilityIdentifier("move-unfinished-finish")
      }
      if banner.actions.contains(.cancelMove) {
        Button(MoveAction.cancelMove.title) { choose(.cancelMove) }
          .buttonStyle(.floatingSecondary)
          .accessibilityIdentifier("move-unfinished-cancel")
      }
    }
    .padding(MacTheme.Space.x14)
    .floatingSurface(.menu)
    .accessibilityElement(children: .contain)
    .accessibilityIdentifier("move-unfinished")
  }
}
