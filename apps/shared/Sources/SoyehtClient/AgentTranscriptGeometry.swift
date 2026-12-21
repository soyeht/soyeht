import CoreGraphics
import SwiftUI

/// What a transcript's scroll view reports of itself.
struct AgentTranscriptGeometry: Equatable, Sendable {
  var contentHeight: CGFloat
  var containerHeight: CGFloat
  var offsetY: CGFloat

  var distanceFromBottom: CGFloat { contentHeight - containerHeight - offsetY }
  /// The furthest the content can be scrolled; none when it fits.
  var maxOffsetY: CGFloat { max(0, contentHeight - containerHeight) }
}

/// Whether a transcript follows its newest line, and the rule that keeps it there.
///
/// A transcript is pinned until the person scrolls up, and stays pinned however the content
/// changes: it does not ask where the scroll view happens to be. A reply streams in, rows are
/// measured after the scroll to the bottom already ran (rows not laid out have estimated
/// heights), a "Thought" row collapses, a harness switch replaces the rows, the composer grows
/// with a long draft, a pane is added beside it; in each, the scroll view is for a moment short
/// of its end, and often moves its own offset (it keeps a row in place while the rows around it
/// change size). A pin read from that position, or released by an offset that went down, would
/// be lost and never taken back, which left the answer under the composer.
///
/// So the pin is released only by what the scroll view says is a person (`byPerson`: a finger or
/// a wheel driving it, not a layout pass or the scroll the transcript asked for), whatever the
/// offset does otherwise. And pinned, the transcript is taken to its end whenever a report finds
/// it short of it, not only when the content or the room changed: a scroll to the bottom that
/// lands short (estimated row heights) is asked again by the report of where it landed.
///
/// It is taken back when the person scrolls down to the end, or by what the person sends, or by
/// a harness switch (`repin`).
struct AgentTranscriptPin: Equatable, Sendable {
  /// How near the end counts as reaching it when the person scrolls down to it: a rounding, and a
  /// line the person stops just short of.
  static let reachedDistance: CGFloat = 16
  /// How far from the end still shows the whole last line: the scroll to the bottom leaves none.
  static let settledDistance: CGFloat = 1

  private(set) var isPinned: Bool

  /// A transcript follows its newest line when it is opened, unless it is opened where the person
  /// left it higher up (`AgentTranscriptScroll.place`): the restoration scrolls to that row, and a
  /// pinned transcript would take it back to the end.
  init(following: Bool = true) { isPinned = following }

  /// Pins the transcript again: the person sent a message, or the conversation was replaced.
  mutating func repin() { isPinned = true }

  /// Records what the scroll view reported; returns whether the transcript must be taken to its
  /// end now. `byPerson` is whether a person is driving the scroll view as it reports.
  mutating func observe(
    from old: AgentTranscriptGeometry, to new: AgentTranscriptGeometry, byPerson: Bool
  ) -> Bool {
    // Where the scroll view stays when the content or the room changes under it.
    let held = min(old.offsetY, new.maxOffsetY)
    if byPerson, new.offsetY < held - Self.settledDistance {
      isPinned = false
    } else if new.offsetY > old.offsetY + Self.settledDistance,
      new.distanceFromBottom <= Self.reachedDistance
    {
      isPinned = true
    }
    return isPinned && new.distanceFromBottom > Self.settledDistance
  }
}

/// The newest row of a transcript: it changes when a message is added and when the rows are
/// replaced, and a streamed chunk of the newest message does not change it.
struct AgentTranscriptNewest: Equatable, Sendable {
  let count: Int
  let id: String?
}

extension View {
  /// Takes the transcript to its end whenever it is pinned and a report finds it short of it
  /// (`AgentTranscriptPin`); a person's scroll, told by the scroll phase, releases the pin.
  /// Before macOS 15 and iOS 18 the scroll view does not say where it is, and the transcript
  /// follows only a new message.
  @ViewBuilder func keepsAtBottom(_ proxy: ScrollViewProxy, pin: Binding<AgentTranscriptPin>)
    -> some View
  {
    if #available(macOS 15, iOS 18, *) {
      modifier(TranscriptBottomKeeper(proxy: proxy, pin: pin))
    } else {
      self
    }
  }
}

@available(macOS 15, iOS 18, *)
extension ScrollPhase {
  /// A person is driving the scroll view: a finger down or moving, a wheel, the momentum after
  /// either. Not the scroll the transcript asked for (`animating`), and not a layout pass.
  var isPerson: Bool {
    switch self {
    case .tracking, .interacting, .decelerating: true
    case .idle, .animating: false
    @unknown default: false
    }
  }
}

@available(macOS 15, iOS 18, *)
private struct TranscriptBottomKeeper: ViewModifier {
  let proxy: ScrollViewProxy
  @Binding var pin: AgentTranscriptPin
  @State private var byPerson = false

  func body(content: Content) -> some View {
    content.onScrollPhaseChange { _, phase in
      byPerson = phase.isPerson
    }.onScrollGeometryChange(for: AgentTranscriptGeometry.self) { geometry in
      AgentTranscriptGeometry(
        contentHeight: geometry.contentSize.height, containerHeight: geometry.containerSize.height,
        offsetY: geometry.contentOffset.y)
    } action: { old, new in
      var next = pin
      let follow = next.observe(from: old, to: new, byPerson: byPerson)
      if next != pin { pin = next }
      if follow { proxy.scrollTo(AgentConversationFollow.bottomAnchor, anchor: .bottom) }
    }
  }
}
