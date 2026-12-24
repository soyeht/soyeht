import CoreGraphics
import SwiftUI

/// What a transcript's scroll view reports of itself.
struct AgentTranscriptGeometry: Equatable, Sendable {
  var contentHeight: CGFloat
  var containerHeight: CGFloat
  var offsetY: CGFloat
  var containerWidth: CGFloat = 0

  var distanceFromBottom: CGFloat { contentHeight - containerHeight - offsetY }
  /// The furthest the content can be scrolled; none when it fits.
  var maxOffsetY: CGFloat { max(0, contentHeight - containerHeight) }
}

/// Whether a transcript follows its newest line, and the rule that keeps it there.
///
/// A transcript is pinned until the person scrolls up (`TranscriptPersonInput`), and stays pinned
/// however the content and the offset change otherwise. It does not ask where the scroll view
/// happens to be: a reply streams in, a "Thought" row collapses, the composer grows with a long
/// draft, a pane is added beside it, the rows are replaced, and the lazy stack that lays them out
/// only estimates the height of those it has not drawn, so it moves the offset by itself as it
/// measures them. In each the scroll view is for a moment short of its end, and a pinned
/// transcript is taken there again by every report that finds it short of it.
///
/// It is taken back when the person scrolls down to the end, and whenever the app takes the
/// transcript there itself: for what the person sends, a request that waits for an answer, a
/// restoration that ends at the bottom or a harness switch (`repin`).
struct AgentTranscriptPin: Equatable, Sendable {
  /// How near the end counts as reaching it when the person scrolls down to it: a rounding, and a
  /// line the person stops just short of.
  static let reachedDistance: CGFloat = 16
  /// How far from the end still shows the whole last line: the scroll to the bottom leaves none.
  static let settledDistance: CGFloat = 1

  private(set) var isPinned: Bool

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

  /// The pin for the view that restores `scroll` over these rows: where the restoration goes,
  /// which is the end when the row the person left is gone. With no row to judge by yet, the
  /// saved place says.
  static func opened(on scroll: AgentTranscriptScroll, rowIds: [String]) -> AgentTranscriptPin {
    opened(at: rowIds.isEmpty ? scroll.place : scroll.restoration(rowIds: rowIds))
  }

  /// Pins the transcript again: the app takes it to its end.
  mutating func repin() {
    isPinned = true
  }

  /// Lets go of the newest line: a scroll the person asked for by other means than the pointer.
  mutating func release() {
    isPinned = false
  }

  /// Records what the scroll view reported; returns whether the transcript must be taken to its
  /// end now. `byPerson` is whether a person is moving the scroll view as it reports.
  mutating func observe(
    from old: AgentTranscriptGeometry, to new: AgentTranscriptGeometry, byPerson: Bool
  ) -> Bool {
    if byPerson {
      // Where the scroll view stays when the content or the room changes under it.
      let held = min(old.offsetY, new.maxOffsetY)
      if new.offsetY < held && new.distanceFromBottom > Self.settledDistance {
        isPinned = false
      } else if new.offsetY > old.offsetY + Self.settledDistance,
        new.distanceFromBottom <= Self.reachedDistance
      {
        repin()
      }
      return false
    }
    return old != new && isShort(new)
  }

  /// Whether a transcript at `geometry` is pinned and short of its end.
  func isShort(_ geometry: AgentTranscriptGeometry) -> Bool {
    isPinned && geometry.distanceFromBottom > Self.settledDistance
  }
}

/// What makes a transcript's content another one: a message written, a row added or removed, a row
/// the person opened or closed. A height the lazy stack estimates again is none of these.
struct TranscriptContent: Equatable, Sendable {
  /// The newest revision any of its messages was written at.
  var revision: UInt64 = 0
  var rows = 0
  var open: [AgentRowDisclosure] = []
}

/// How often the transcript may be taken to its end. A lazy stack estimates its height again as it
/// is scrolled, up or down, so a scroll that lands short can report another height for as long as
/// it is asked: a height starts no new count. One content in one room is taken there `limit` times
/// (the estimate has been seen to need about a hundred to reach the end), and then the transcript
/// stays where it is until its content or its room changes. A height that has not grown since the
/// last scroll is also held to `burst` scrolls in a `window`; a reply that streams grows, and is
/// followed chunk after chunk. Whatever the content does, `unmovedLimit` scrolls in a row that
/// leave the offset where it was are the last until the view moves or its room changes. It is not
/// part of the pin, so that counting a scroll redraws nothing.
struct TranscriptFollowBudget {
  static let limit = 256
  static let burst = 16
  static let unmovedLimit = 32
  static let window = Duration.milliseconds(500)

  enum Verdict: Equatable {
    case follow
    /// Too many scrolls in a row with nothing new: ask again after a while.
    case later
    /// This content in this room was asked for enough.
    case stop
  }

  private var content = TranscriptContent()
  private var room = CGSize(width: -1, height: -1)
  private var spent = 0
  /// The offset the last scroll was asked from, and how many in a row were asked from it: a
  /// scroll that moves nothing is not asked for for ever, whatever the content does meanwhile.
  private var askedFrom = CGFloat.nan
  private var unmoved = 0
  /// The content's height at the last scroll.
  private var followed: CGFloat = -1
  private var windowStart: ContinuousClock.Instant?
  private var inWindow = 0

  mutating func spend(
    on content: TranscriptContent, at geometry: AgentTranscriptGeometry,
    now: ContinuousClock.Instant
  ) -> Verdict {
    let room = CGSize(width: geometry.containerWidth, height: geometry.containerHeight)
    if content != self.content || room != self.room {
      if room != self.room { askedFrom = .nan }
      self.content = content
      self.room = room
      spent = 0
    }
    let unmoved = geometry.offsetY == askedFrom ? self.unmoved + 1 : 0
    guard spent < Self.limit, unmoved < Self.unmovedLimit else { return .stop }
    if geometry.contentHeight <= followed {
      if let windowStart, windowStart.duration(to: now) < Self.window {
        guard inWindow < Self.burst else { return .later }
      } else {
        windowStart = now
        inWindow = 0
      }
      inWindow += 1
    }
    followed = geometry.contentHeight
    askedFrom = geometry.offsetY
    self.unmoved = unmoved
    spent += 1
    return .follow
  }
}

/// The end of a transcript's content, padding included: a scroll to it leaves the last line whole
/// above the composer, with the same room under it as above the first row. It and the newest row
/// are elements of a `ForEach`: a lazy stack scrolls to such an element by its id while it is not
/// laid out, and does nothing for a view it has not laid out.
struct AgentTranscriptEnd: View {
  var body: some View {
    ForEach([AgentConversationFollow.bottomAnchor], id: \.self) { _ in
      Color.clear.frame(height: PaneInteriorMetrics.cardVerticalPadding)
    }
  }
}

/// The newest row of a transcript: it changes when a message is added and when the rows are
/// replaced, and a streamed chunk of the newest message does not change it.
struct AgentTranscriptNewest: Equatable, Sendable {
  let count: Int
  let id: String?
}

extension View {
  /// A transcript shorter than its pane lies at the bottom of it. The keeper takes a longer one to
  /// its end: an anchor that sets the offset puts it where a lazy stack estimates the end to be,
  /// where it may have laid out no row and nothing reports again. Before macOS 15 and iOS 18,
  /// which have no keeper, the anchor does both.
  @ViewBuilder func liesAtBottom(opensAtEnd: Bool) -> some View {
    if #available(macOS 15, iOS 18, *) {
      defaultScrollAnchor(.bottom, for: .alignment)
    } else {
      defaultScrollAnchor(opensAtEnd ? .bottom : nil)
    }
  }

  /// Takes the transcript to its end whenever it is pinned and a report finds it short of it
  /// (`AgentTranscriptPin`); a person's scroll releases the pin. Before macOS 15 and iOS 18 the
  /// scroll view does not say where it is, and the transcript follows only a new message.
  @ViewBuilder func keepsAtBottom(
    _ proxy: ScrollViewProxy, pin: Binding<AgentTranscriptPin>, content: TranscriptContent
  ) -> some View {
    if #available(macOS 15, iOS 18, *) {
      modifier(TranscriptBottomKeeper(proxy: proxy, pin: pin, content: content))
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

/// What the keeper remembers without redrawing anything for it.
@MainActor private final class TranscriptKeeperMemory {
  /// Made when first read: the modifier's state is given a new one of these on every pass.
  lazy var input = TranscriptPersonInput()
  var latest: AgentTranscriptGeometry?
  /// What the transcript holds now: a retry that waited must not spend on what it held before.
  var content = TranscriptContent()
  var budget = TranscriptFollowBudget()
}

@available(macOS 15, iOS 18, *)
private struct TranscriptBottomKeeper: ViewModifier {
  let proxy: ScrollViewProxy
  @Binding var pin: AgentTranscriptPin
  let content: TranscriptContent
  @State private var byPhase = false
  @State private var memory = TranscriptKeeperMemory()
  /// Counts the reports that were not followed and may be the last, to look again a moment later:
  /// one under a person's input, and the first one, which only says where the view opened.
  @State private var deferred = 0

  func body(content: Content) -> some View {
    watched(content).onChange(of: self.content, initial: true) { _, content in
      memory.content = content
    }.onScrollPhaseChange { _, phase in
      byPhase = phase.isPerson
      if !byPhase { deferred += 1 }
    }.onScrollGeometryChange(for: AgentTranscriptGeometry.self) { geometry in
      AgentTranscriptGeometry(
        contentHeight: geometry.contentSize.height, containerHeight: geometry.containerSize.height,
        offsetY: geometry.contentOffset.y, containerWidth: geometry.containerSize.width)
    } action: { old, new in
      memory.latest = new
      let byPerson = byPhase || memory.input.isActiveNow
      var next = pin
      let follow = next.observe(from: old, to: new, byPerson: byPerson)
      if next != pin { pin = next }
      if follow { scrollToEnd(new) }
      if (byPerson || old == new) && next.isPinned { deferred += 1 }
    }.task(id: deferred) {
      // A pinned transcript that grew under a person's input, without being moved off its end,
      // is taken there once the input is over: no other report may come. Nor may one come for a
      // transcript that opened short of its end, when all its rows have their heights already.
      do {
        try await Task.sleep(for: .seconds(TranscriptPersonInput.lingering))
      } catch { return }
      guard let latest = memory.latest, !byPhase, !memory.input.isActiveNow, pin.isShort(latest)
      else { return }
      scrollToEnd(latest)
    }
  }

  private func scrollToEnd(_ geometry: AgentTranscriptGeometry) {
    switch memory.budget.spend(on: memory.content, at: geometry, now: .now) {
    case .follow: proxy.scrollTo(AgentConversationFollow.bottomAnchor, anchor: .bottom)
    case .later: deferred += 1
    case .stop: break
    }
  }

  @ViewBuilder private func watched(_ content: Content) -> some View {
    #if os(macOS)
      content.background(TranscriptInputWatcher(input: memory.input))
    #else
      content
    #endif
  }
}
