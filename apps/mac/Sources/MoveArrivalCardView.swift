import SoyehtClient
import SwiftUI

/// What a pane says once its session came from another computer (contract 26, section 10.2): where
/// from, how the conversation continued and what this computer warned of. The words are
/// `MoveArrivalMarker`; this draws them in the card the record is.
struct MoveArrivalCardView: View {
  let arrival: MoveArrivalMarker
  let text: (Date) -> String

  var body: some View {
    MoveMarkerCard(text: text, identifier: "move-arrival") {
      ForEach(Array(arrival.lines.enumerated()), id: \.offset) { _, line in
        Text(verbatim: line)
          .font(MacTheme.ui(MacTheme.TypeScale.caption))
          .foregroundStyle(MacTheme.muted)
          .fixedSize(horizontal: false, vertical: true)
      }
    }
  }
}
