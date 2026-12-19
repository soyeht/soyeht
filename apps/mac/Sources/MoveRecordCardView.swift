import SoyehtClient
import SoyehtProtocol
import SwiftUI

/// The flat card both the record and the arrival of a move are (contract 26, section 10.2): the
/// words of the marker with an arrow, and what goes under them.
struct MoveMarkerCard<Content: View>: View {
  let text: String
  let identifier: String
  @ViewBuilder let content: Content

  var body: some View {
    VStack(alignment: .leading, spacing: MacTheme.Space.x8) {
      Label(text, systemImage: "arrow.right.circle")
        .font(MacTheme.ui(MacTheme.TypeScale.control, weight: .semibold))
        .foregroundStyle(MacTheme.ink)
        .accessibilityIdentifier("\(identifier)-text")
      content
    }
    .padding(MacTheme.Space.x12)
    .frame(maxWidth: .infinity, alignment: .leading)
    .paneCard()
    .accessibilityElement(children: .contain)
    .accessibilityIdentifier(identifier)
  }
}

/// What a pane says once its session moved to another computer (contract 26, section 10.2): where
/// it went, with "Open there" and "Bring it back". A flat card of the approved interior. The words
/// and what the buttons can do are `MoveRecordCard`; this draws them.
struct MoveRecordCardView: View {
  let card: MoveRecordCard
  let bringBack: () -> Void

  var body: some View {
    MoveMarkerCard(text: card.record.text, identifier: "move-record") {
      HStack(spacing: MacTheme.Space.x8) {
        Spacer()
        // The other computer's panes are not in this window yet (contract 22): the button is there
        // and says why it does nothing.
        Button(ClientPolicy.moveOpenThere) {}
          .buttonStyle(.paneSecondary)
          .disabled(true)
          .help(card.openThereReason)
          .accessibilityIdentifier("move-open-there")
        Button(ClientPolicy.moveBringBack, action: bringBack)
          .buttonStyle(.panePrimary)
          .disabled(!card.canBringBack)
          .help(card.bringBackReason ?? "")
          .accessibilityIdentifier("move-bring-back")
      }
    }
  }
}
