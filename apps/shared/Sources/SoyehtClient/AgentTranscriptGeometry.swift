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
/// The transcript is *settling* from a change of the content or the room, or from a scroll to its
/// end being asked, until a report shows it at its end. While settling, a pinned transcript is
/// taken to its end by every report that finds it short of it: a scroll to the bottom that lands
/// short (estimated row heights) is asked again by the report of where it landed, and an offset
/// the scroll view moves by itself does not release the pin.
///
/// Outside settling, and in every report a person is driving (`byPerson`: a finger or a wheel,
/// told by the scroll phase), an offset that moves up releases the pin. The scroll phase can miss
/// a person (a mouse wheel in lines, a click in the scrollbar track, the keyboard, VoiceOver), so
/// a move up at rest is a person whatever the phase says; and a person is never followed.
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
  private(set) var isSettling = false

  /// A pin that follows the newest line, or one that starts where the person left it higher up
  /// (`opened(at:)`).
  init(following: Bool = true) { isPinned = following }

  /// The pin a transcript view starts with. One opened where the person left it higher up
  /// (`AgentTranscriptScroll.place`) starts unpinned: its restoration scrolls to that row, and a
  /// pinned transcript would take it back to the end. Before macOS 15 and iOS 18 nothing reports
  /// the scroll, so nothing could pin it again: it keeps the pin it had.
  static func opened(at place: AgentTranscriptScroll.Place) -> AgentTranscriptPin {
    guard #available(macOS 15, iOS 18, *) else { return AgentTranscriptPin() }
    return AgentTranscriptPin(following: place == .bottom)
  }

  /// Pins the transcript again: the person sent a message, or the conversation was replaced. The
  /// scroll to the end that comes with it is a settling one.
  mutating func repin() {
    isPinned = true
    isSettling = true
  }

  /// Records what the scroll view reported; returns whether the transcript must be taken to its
  /// end now. `byPerson` is whether a person is driving the scroll view as it reports.
  mutating func observe(
    from old: AgentTranscriptGeometry, to new: AgentTranscriptGeometry, byPerson: Bool
  ) -> Bool {
    let resized =
      old.contentHeight != new.contentHeight || old.containerHeight != new.containerHeight
    // Where the scroll view stays when the content or the room changes under it.
    let held = min(old.offsetY, new.maxOffsetY)
    let movedUp = new.offsetY < held && new.distanceFromBottom > Self.settledDistance
    if movedUp && (byPerson || (!resized && !isSettling)) {
      isPinned = false
    } else if new.offsetY > old.offsetY + Self.settledDistance,
      new.distanceFromBottom <= Self.reachedDistance
    {
      isPinned = true
    }
    if isPinned && resized { isSettling = true }
    let follows =
      isPinned && !byPerson && isSettling && new.distanceFromBottom > Self.settledDistance
    // At its end: not short of it, and not past it by an offset the scroll view has yet to clamp.
    if !isPinned || abs(new.offsetY - new.maxOffsetY) <= Self.settledDistance { isSettling = false }
    return follows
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
