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
/// heights), a harness switch replaces the rows, and the composer grows with a long draft; in
/// each, the scroll view is for a moment short of its end, and a pin that was read from that
/// position would be lost and never taken back. Pinned, every change of the content or the room
/// takes the transcript to its end.
///
/// The pin is released by the person scrolling up, which is an offset below the one the scroll
/// view held, once what a change of size forces on it (the clamp when the room grows) is
/// allowed for. It is taken back when the person scrolls down to the end, or by what the person
/// sends, or by a harness switch (`repin`).
struct AgentTranscriptPin: Equatable, Sendable {
  /// How near the end counts as reaching it when the person scrolls down to it: a rounding, and a
  /// line the person stops just short of.
  static let reachedDistance: CGFloat = 16
  /// How far from the end still shows the whole last line: the scroll to the bottom leaves none.
  static let settledDistance: CGFloat = 1

  private(set) var isPinned = true

  /// Pins the transcript again: the person sent a message, or the conversation was replaced.
  mutating func repin() { isPinned = true }

  /// Records what the scroll view reported; returns whether the transcript must be taken to its
  /// end now.
  mutating func observe(from old: AgentTranscriptGeometry, to new: AgentTranscriptGeometry) -> Bool
  {
    let resized =
      old.contentHeight != new.contentHeight || old.containerHeight != new.containerHeight
    // Where the scroll view stays when the content or the room changes under it.
    let held = min(old.offsetY, new.maxOffsetY)
    if new.offsetY < held - Self.settledDistance {
      isPinned = false
    } else if new.offsetY > old.offsetY + Self.settledDistance,
      new.distanceFromBottom <= Self.reachedDistance
    {
      isPinned = true
    }
    return resized && isPinned && new.distanceFromBottom > Self.settledDistance
  }
}

/// The newest row of a transcript: it changes when a message is added and when the rows are
/// replaced, and a streamed chunk of the newest message does not change it.
struct AgentTranscriptNewest: Equatable, Sendable {
  let count: Int
  let id: String?
}

extension View {
  /// Takes the transcript to its end while it is pinned and its content or room changes
  /// (`AgentTranscriptPin`). Before macOS 15 and iOS 18 the scroll view does not say where it
  /// is, and the transcript follows only a new message.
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
private struct TranscriptBottomKeeper: ViewModifier {
  let proxy: ScrollViewProxy
  @Binding var pin: AgentTranscriptPin

  func body(content: Content) -> some View {
    content.onScrollGeometryChange(for: AgentTranscriptGeometry.self) { geometry in
      AgentTranscriptGeometry(
        contentHeight: geometry.contentSize.height, containerHeight: geometry.containerSize.height,
        offsetY: geometry.contentOffset.y)
    } action: { old, new in
      var next = pin
      let follow = next.observe(from: old, to: new)
      if next != pin { pin = next }
      if follow { proxy.scrollTo(AgentConversationFollow.bottomAnchor, anchor: .bottom) }
    }
  }
}
