import CoreGraphics
import SwiftUI

/// What a transcript's scroll view reports of itself, and the rule that keeps it at the newest
/// message: a transcript that was at its bottom stays there while it grows (a reply streams in,
/// a message arrives) and while the room it has shrinks (the composer grows with a long draft), and
/// one the person scrolled up is left where it is.
struct AgentTranscriptGeometry: Equatable, Sendable {
  /// How far from the bottom still counts as being at it: a rounding, and the line the last row
  /// leaves under it.
  static let bottomTolerance: CGFloat = 24

  var contentHeight: CGFloat
  var containerHeight: CGFloat
  var offsetY: CGFloat

  var distanceFromBottom: CGFloat { contentHeight - containerHeight - offsetY }
  var isAtBottom: Bool { distanceFromBottom <= Self.bottomTolerance }

  /// Whether the transcript must be taken to its bottom after `old` became `self`: it was at the
  /// bottom, the content or the room changed, and it no longer is. A change of the offset alone is
  /// the person scrolling, which is theirs, and so is a change that also moved the offset up: they
  /// scrolled in the same event, and an animated scroll to the bottom would race theirs.
  func mustFollow(from old: AgentTranscriptGeometry) -> Bool {
    let resized = old.contentHeight != contentHeight || old.containerHeight != containerHeight
    return resized && old.isAtBottom && !isAtBottom && offsetY >= old.offsetY
  }
}

extension View {
  /// Takes the transcript to its bottom when it was there and its content or room changed
  /// (`AgentTranscriptGeometry.mustFollow`), and reports whether it is at the bottom. Before
  /// macOS 15 and iOS 18 the scroll view does not say where it is, and the transcript follows
  /// only a new message.
  @ViewBuilder func keepsAtBottom(_ proxy: ScrollViewProxy, atBottom: Binding<Bool>) -> some View {
    if #available(macOS 15, iOS 18, *) {
      modifier(TranscriptBottomKeeper(proxy: proxy, atBottom: atBottom))
    } else {
      self
    }
  }
}

@available(macOS 15, iOS 18, *)
private struct TranscriptBottomKeeper: ViewModifier {
  let proxy: ScrollViewProxy
  @Binding var atBottom: Bool

  func body(content: Content) -> some View {
    content.onScrollGeometryChange(for: AgentTranscriptGeometry.self) { geometry in
      AgentTranscriptGeometry(
        contentHeight: geometry.contentSize.height, containerHeight: geometry.containerSize.height,
        offsetY: geometry.contentOffset.y)
    } action: { old, new in
      if new.mustFollow(from: old) {
        proxy.scrollTo(AgentConversationFollow.bottomAnchor, anchor: .bottom)
      } else {
        atBottom = new.isAtBottom
      }
    }
  }
}
