import SoyehtClient
import SoyehtProtocol
import SwiftUI

/// The flat card both the record and the arrival of a move are (contract 26, section 10.2): the
/// words of the marker with an arrow, and what goes under them.
struct MoveMarkerCard<Content: View>: View {
  let text: (Date) -> String
  let identifier: String
  @ViewBuilder let content: Content

  var body: some View {
    VStack(alignment: .leading, spacing: MacTheme.Space.x8) {
      // The words say how long ago it was.
      TimelineView(.periodic(from: .now, by: 60)) { timeline in
        Label(text(timeline.date), systemImage: "arrow.right.circle")
          .font(MacTheme.ui(MacTheme.TypeScale.control, weight: .semibold))
          .foregroundStyle(MacTheme.ink)
          .accessibilityIdentifier("\(identifier)-text")
      }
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
/// it went, with "Open there" and "Bring it back", or "Release it here anyway" when the computer it went
/// to is not in the window. A flat card of the approved interior. The words and what the buttons can do
/// are `MoveRecordCard`; this draws them.
struct MoveRecordCardView: View {
  let card: MoveRecordCard
  let text: (Date) -> String
  let answer: () -> Void

  var body: some View {
    MoveMarkerCard(text: text, identifier: "move-record") {
      if let note = card.note {
        Text(verbatim: note)
          .font(MacTheme.ui(MacTheme.TypeScale.caption))
          .foregroundStyle(MacTheme.secondary)
          .fixedSize(horizontal: false, vertical: true)
          .accessibilityIdentifier("move-record-note")
      }
      HStack(spacing: MacTheme.Space.x8) {
        Spacer()
        switch card.action {
        case .cancelMove:
          Button(ClientPolicy.moveBringBack, action: answer)
            .buttonStyle(.panePrimary)
            .accessibilityIdentifier("move-bring-back")
        case .force:
          Button(MoveAction.force.title, action: answer)
            .buttonStyle(.paneSecondary)
            .accessibilityIdentifier("move-release")
        case .finish, nil: EmptyView()
        }
        // The window does not go from the record to the pane on the other computer yet: the button
        // is there and says so.
        Button(ClientPolicy.moveOpenThere) {}
          .buttonStyle(.paneSecondary)
          .disabled(true)
          .help(card.openThereReason)
          .accessibilityIdentifier("move-open-there")
      }
    }
  }
}
