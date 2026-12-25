import SwiftUI

/// The rows of a transcript, one under the other, with `AgentTranscriptEnd` under the newest.
///
/// A lazy stack guesses the heights of the rows it has not laid out, and guesses them again as it
/// is scrolled. After one tall row, a pasted page say, it took a transcript to the end of a height
/// it does not have, past its last row, where no row is in view and so nothing is measured again:
/// the pane was blank until the person scrolled it. With a lazy stack above rows that are always
/// laid out, a scroll down into those was undone (macOS 27). So nothing is lazy on the Mac: the
/// rows around the viewport are laid out (`AgentTranscriptLayout`), and those above and below leave
/// their space. A phone and an iPad keep the lazy stack.
struct AgentTranscriptStack<Header: View, Rows: View, Footer: View>: View {
  let layout: AgentTranscriptLayout
  let rows: AgentTranscriptRows
  /// Where a view that has laid nothing out yet opens.
  let place: AgentTranscriptScroll.Place
  @ViewBuilder let header: Header
  /// Draws the rows of a range, each with `reportsPlace`.
  @ViewBuilder let row: (Range<Int>) -> Rows
  @ViewBuilder let footer: Footer

  var body: some View {
    #if os(macOS)
      ruled
    #else
      LazyVStack(spacing: PaneInteriorMetrics.stackSpacing) {
        header
        row(0..<rows.ids.count)
        footer
        AgentTranscriptEnd()
      }.scrollTargetLayout().padding(.top, PaneInteriorMetrics.cardVerticalPadding)
    #endif
  }

  #if os(macOS)
    @ViewBuilder private var ruled: some View {
      let laid = layout.rows(rows, from: place)
      let above = layout.space(rows, 0..<laid.lowerBound)
      let below = layout.space(rows, laid.upperBound..<rows.ids.count)
      VStack(spacing: PaneInteriorMetrics.stackSpacing) {
        header
        if above > 0 { Color.clear.frame(height: above) }
        row(laid)
        if below > 0 { Color.clear.frame(height: below) }
        footer
        AgentTranscriptEnd()
      }
      .frame(maxWidth: .infinity).scrollTargetLayout()
      // In the space the rows report in, as it is in the content the scroll view counts.
      .padding(.top, PaneInteriorMetrics.cardVerticalPadding)
      .background { TranscriptScrollMarker(scroller: layout.scroller) }
      .coordinateSpace(.named(TranscriptContentSpace.name))
      .onAppear { layout.open(rows, at: place) }
    }
  #endif
}

private enum TranscriptContentSpace {
  static let name = "transcript-content"
}

/// Says where a row is when that changes, and once more each time the layout asks.
private struct TranscriptRowPlace: ViewModifier {
  private struct Answer: Equatable, Sendable {
    let frame: CGRect
    let asked: Int
  }

  let id: String
  let layout: AgentTranscriptLayout

  func body(content: Content) -> some View {
    let asked = layout.asked
    content.onGeometryChange(for: Answer.self) {
      Answer(frame: $0.frame(in: .named(TranscriptContentSpace.name)), asked: asked)
    } action: {
      layout.placed(id, at: $0.frame)
    }
  }
}

extension View {
  /// Tells the layout where a row of an `AgentTranscriptStack` is in its content.
  @ViewBuilder func reportsPlace(_ id: String, to layout: AgentTranscriptLayout) -> some View {
    if AgentTranscriptLayout.isUsed {
      modifier(TranscriptRowPlace(id: id, layout: layout))
    } else {
      self
    }
  }
}
