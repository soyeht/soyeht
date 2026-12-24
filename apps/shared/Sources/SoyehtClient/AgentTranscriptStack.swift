import SwiftUI

enum AgentTranscriptTail {
  /// How many of the newest rows are always laid out, so that the end does not rest on a guess: at
  /// least the height of a tall pane in rows of one line. A rule of this layout, in rows. It is not
  /// `ClientPolicy.capsOffscreenMessages`, which has the same value and says how many messages a
  /// replica holds for a pane that is not shown: either may change without the other.
  static let newestRows = 50
}

/// The rows of a transcript, one under the other, with `AgentTranscriptEnd` under the newest.
///
/// The older rows are laid out only as they come into view, and until then a lazy stack guesses
/// their height from the rows it has laid out. After one tall row, a pasted page say, it guesses
/// short rows as tall. A transcript of lazy rows only was then taken to the end of a height it does
/// not have, past its last row, where no row is in view and so nothing is measured again: the pane
/// was blank until the person scrolled it or gave it another size. So the newest rows are always
/// laid out. The end of the content is their end, whatever height the older rows are guessed to
/// have, and a transcript at its end has them in view.
struct AgentTranscriptStack<Older: View, Newest: View>: View {
  /// Whether anything stands above the newest rows: with nothing there, no space is left for it.
  let hasOlder: Bool
  @ViewBuilder let older: Older
  @ViewBuilder let newest: Newest

  var body: some View {
    VStack(spacing: 0) {
      if hasOlder {
        LazyVStack(spacing: PaneInteriorMetrics.stackSpacing) { older }.scrollTargetLayout()
          .padding(.bottom, PaneInteriorMetrics.stackSpacing)
      }
      VStack(spacing: PaneInteriorMetrics.stackSpacing) {
        newest
        AgentTranscriptEnd()
      }.frame(maxWidth: .infinity).scrollTargetLayout()
    }
  }
}
