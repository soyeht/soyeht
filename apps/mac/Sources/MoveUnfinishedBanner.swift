import SoyehtClient
import SoyehtProtocol
import SwiftUI

/// "A move to {machine} didn't finish." (contract 26, section 10.5), with Finish and Cancel the
/// move. The words and the choice of the move are `MoveOpenMoves`; this draws them.
struct MoveUnfinishedBanner: View {
  let banner: MoveBanner
  let choose: (MoveAction) -> Void

  var body: some View {
    HStack(spacing: MacTheme.Space.x12) {
      Text(verbatim: banner.move.text)
        .font(MacTheme.ui(MacTheme.TypeScale.caption))
        .foregroundStyle(MacTheme.ink)
        .lineLimit(2)
      // A move this window cannot reach the other end of is told, and not offered.
      if banner.canFinish {
        Button(ClientPolicy.moveFinish) { choose(.finish) }
          .buttonStyle(.floatingPrimary)
          .accessibilityIdentifier("move-unfinished-finish")
        Button(ClientPolicy.moveCancelMove) { choose(.cancelMove) }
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
