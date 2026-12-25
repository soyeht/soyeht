import SwiftUI

#if os(macOS)
  import AppKit
#endif

/// The moves the app made that no report has shown yet, so that none is taken for the person's: the
/// new height, the new offset and what the person scrolled meanwhile come in one report or in
/// several.
struct TranscriptOwnMoves {
  private var points: CGFloat = 0
  private var start: AgentTranscriptGeometry?

  mutating func add(_ points: CGFloat) { self.points += points }

  /// Where the view would be had the person not scrolled, to compare `new` with. `offset` is where
  /// the scroll view is by now. None while `new` does not say so yet: another report will.
  mutating func before(
    _ new: AgentTranscriptGeometry, from old: AgentTranscriptGeometry, at offset: CGFloat
  ) -> AgentTranscriptGeometry? {
    guard points != 0 else { return old }
    var before = start ?? old
    guard abs(offset - new.offsetY) < 1 else {
      start = before
      return nil
    }
    before.offsetY += points
    if abs(before.offsetY - new.offsetY) < 0.5 { before.offsetY = new.offsetY }
    self = TranscriptOwnMoves()
    return before
  }
}

/// Moves the scroll view a transcript is in to a point, at once. SwiftUI scrolls only to a row, a
/// turn later, and a scroll asked for as the rows laid out change can be lost. On the Mac only
/// (`AgentTranscriptLayout`): elsewhere it moves nothing and says so.
@MainActor final class TranscriptScroller {
  /// How far from its end a scroll view still counts as pushed there: a rounding.
  private nonisolated static let rounding: CGFloat = 1

  /// Where a view goes whose content grew by `points` above it. `offset` is where it was before.
  /// Content that got shorter has by now pushed the view back to its new end, and that push must
  /// not be counted twice.
  nonisolated static func target(
    now: CGFloat, before offset: CGFloat?, by points: CGFloat, end: CGFloat
  ) -> CGFloat {
    guard let offset, now < offset, now >= end - rounding else { return now + points }
    return offset + points
  }

  #if os(macOS)
    private var moves = TranscriptOwnMoves()
    private var owed = 0
    /// Whether the rest of a move is still to come, in the next turn.
    var isOnItsWay: Bool { owed > 0 }
    /// Where the scroll view is, which SwiftUI may not have reported yet.
    var offset: CGFloat? { scroll?.contentView.bounds.origin.y }
    /// What the scroll view says of itself, as SwiftUI would report it.
    var geometry: AgentTranscriptGeometry? {
      guard let scroll, let content = scroll.documentView else { return nil }
      let clip = scroll.contentView.bounds
      return AgentTranscriptGeometry(
        contentHeight: content.frame.height, containerHeight: clip.height, offsetY: clip.origin.y,
        containerWidth: clip.width)
    }
    weak var marker: NSView?
    private var scroll: NSScrollView? { marker?.enclosingScrollView }

    /// Goes to the end of the content; returns whether there was a scroll view to move.
    @discardableResult func moveToEnd() -> Bool {
      guard let scroll else { return false }
      move(scroll, to: end(scroll))
      return true
    }

    /// Scrolls by a viewport less the lines AppKit keeps in view. It is the person's move, so it is not
    /// among the app's (`moves`). At once: AppKit's own page is an animation to a fixed point, which
    /// would undo each move made on its way for a row measured above.
    func page(up: Bool) {
      guard let scroll else { return }
      let clip = scroll.contentView
      let step = clip.bounds.height - scroll.verticalPageScroll
      let y = min(max(0, clip.bounds.origin.y + (up ? -step : step)), end(scroll))
      // Said as a scroll of the person, or SwiftUI on macOS 27 still holds the view to the end it was
      // at, and takes it back there once the content grows: the answer, or a row that is measured.
      let say = { NotificationCenter.default.post(name: $0, object: scroll) }
      say(NSScrollView.willStartLiveScrollNotification)
      clip.setBoundsOrigin(NSPoint(x: clip.bounds.origin.x, y: y))
      scroll.reflectScrolledClipView(clip)
      say(NSScrollView.didLiveScrollNotification)
      say(NSScrollView.didEndLiveScrollNotification)
    }

    /// Puts the lower edge of the viewport at `y` of the content.
    func move(lowerEdgeTo y: CGFloat) {
      guard let scroll else { return }
      let clip = scroll.contentView.bounds
      settle(scroll, at: y - clip.height, from: clip.origin.y)
    }

    func move(by points: CGFloat, from offset: CGFloat?) {
      guard let scroll else { return }
      let now = scroll.contentView.bounds.origin.y
      let target = Self.target(now: now, before: offset, by: points, end: end(scroll))
      settle(scroll, at: target, from: target - points)
    }

    /// Goes where the rows measured by now say. They are measured before the scroll view has the new
    /// height, and it goes no further than the end it knows: a turn later it goes the rest.
    private func settle(_ scroll: NSScrollView, at offset: CGFloat, from start: CGFloat) {
      move(scroll, to: offset, from: start)
      let rest = offset - scroll.contentView.bounds.origin.y
      guard rest > 0 else { return }
      owed += 1
      Task {
        owed -= 1
        move(scroll, to: scroll.contentView.bounds.origin.y + rest)
      }
    }

    /// The layout knows of the moves made so far: no report of SwiftUI is to be corrected for them.
    func movesAreReported() { moves = TranscriptOwnMoves() }

    /// `TranscriptOwnMoves.before`.
    func before(
      _ new: AgentTranscriptGeometry, from old: AgentTranscriptGeometry
    ) -> AgentTranscriptGeometry? {
      guard let scroll else { return old }
      return moves.before(new, from: old, at: scroll.contentView.bounds.origin.y)
    }

    private func move(_ scroll: NSScrollView, to offset: CGFloat, from start: CGFloat? = nil) {
      let clip = scroll.contentView
      let y = min(max(0, offset), end(scroll))
      moves.add(y - (start ?? clip.bounds.origin.y))
      guard y != clip.bounds.origin.y else { return }
      clip.setBoundsOrigin(NSPoint(x: clip.bounds.origin.x, y: y))
      scroll.reflectScrolledClipView(clip)
    }

    private func end(_ scroll: NSScrollView) -> CGFloat {
      max(0, (scroll.documentView?.frame.height ?? 0) - scroll.contentView.bounds.height)
    }
  #else
    var isOnItsWay: Bool { false }
    var offset: CGFloat? { nil }
    var geometry: AgentTranscriptGeometry? { nil }
    func movesAreReported() {}
    @discardableResult func moveToEnd() -> Bool { false }
    func page(up: Bool) {}
    func move(lowerEdgeTo y: CGFloat) {}
    func move(by points: CGFloat, from offset: CGFloat?) {}
    func before(
      _ new: AgentTranscriptGeometry, from old: AgentTranscriptGeometry
    ) -> AgentTranscriptGeometry? { old }
  #endif
}

#if os(macOS)
  /// An empty view in a transcript's content, by which the scroller finds the scroll view it is in.
  /// It is as large as the content, and is laid out after the scroll view that holds it.
  struct TranscriptScrollMarker: NSViewRepresentable {
    let layout: AgentTranscriptLayout

    final class MarkerView: NSView {
      weak var transcript: AgentTranscriptLayout?

      override func setFrameSize(_ newSize: NSSize) {
        super.setFrameSize(newSize)
        needsLayout = true
      }

      override func layout() {
        super.layout()
        transcript?.openAtGoal()
      }
    }

    func makeNSView(context: Context) -> MarkerView { MarkerView() }
    func updateNSView(_ view: MarkerView, context: Context) {
      view.transcript = layout
      layout.scroller.marker = view
    }
  }
#endif
