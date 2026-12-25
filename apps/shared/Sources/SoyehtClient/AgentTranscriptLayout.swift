import SwiftUI

/// The rows a transcript has laid out (`AgentTranscriptRuler` says which) and what keeps the view
/// still when they change.
///
/// SwiftUI does not keep the view on what is in it when the content above changes its height: the
/// offset stays, and the rows move. So the first row in view is watched. Its place in the content
/// changes only when something above it does (rows laid out that were estimated, an older page, a
/// row that opens or closes), and the scroll view is then moved as far, in the same layout pass.
///
/// On the Mac only. A phone and an iPad keep a lazy stack: a move made there under a finger is
/// undone by the pan, so rows that turn out taller than estimated would jump.
@MainActor @Observable final class AgentTranscriptLayout {
  /// The rows laid out, by id: rows come and go around them. With no `last` they go on to the
  /// newest row, whatever is added.
  private struct Span: Equatable {
    var first: String
    var last: String?
  }

  #if os(macOS)
    static let isUsed = true
  #else
    static let isUsed = false
  #endif
  /// The most changes one report makes: beyond each edge rows are added, or let go of. What is
  /// added is measured after it, and the report that brings asks again.
  private static let changesPerReport = 4

  private var span: Span?
  /// How often the heights were forgotten: the space of the rows not laid out is another then,
  /// though the same rows are.
  private var forgotten = 0
  @ObservationIgnored private var ruler = AgentTranscriptRuler()
  /// The first row in view, which must not move when what is above it changes.
  @ObservationIgnored private var kept: String?
  /// The row the transcript is on its way to, whose lower edge is put at the viewport's.
  @ObservationIgnored private var goal: String?
  /// `arrive` was called before that row was measured: the way ends once it is.
  @ObservationIgnored private var arrives = false
  @ObservationIgnored private var reported: AgentTranscriptGeometry?
  @ObservationIgnored let scroller = TranscriptScroller()

  /// Where the rows are that are laid out, and what is known of their heights.
  var frames: [String: CGRect] { ruler.frames }
  var heights: [String: CGFloat] { ruler.heights }

  /// The rows to lay out. A view that has laid none out yet opens at `place`, and so does one that
  /// has none of them left. Before macOS 15, which the app does not run on, the scroll view
  /// does not say where it is, and every row is laid out.
  func rows(_ rows: AgentTranscriptRows, from place: AgentTranscriptScroll.Place) -> Range<Int> {
    guard #available(macOS 15, iOS 18, *) else { return 0..<rows.ids.count }
    return laid(rows) ?? opening(rows, at: place)
  }

  func space(_ rows: AgentTranscriptRows, _ range: Range<Int>) -> CGFloat {
    _ = forgotten
    return ruler.space(rows, range)
  }

  private func opening(
    _ rows: AgentTranscriptRows, at place: AgentTranscriptScroll.Place
  ) -> Range<Int> {
    var last = rows.ids.count - 1
    if case .row(let id) = place { last = rows.ids.firstIndex(of: id) ?? last }
    return ruler.ending(at: last, of: rows)
  }

  private func laid(_ rows: AgentTranscriptRows) -> Range<Int>? {
    guard let span else { return nil }
    let low = rows.ids.firstIndex(of: span.first)
    let high: Int? = span.last.map { rows.ids.lastIndex(of: $0) } ?? rows.ids.count - 1
    if let low, let high, high >= low { return low..<high + 1 }
    // A row at an edge is gone. The others stay, and with them what the person reads.
    guard let left = ruler.measured(rows) else { return nil }
    return span.last == nil ? left.lowerBound..<rows.ids.count : left
  }

  private func lay(out range: Range<Int>, of rows: AgentTranscriptRows) {
    guard !range.isEmpty else { return }
    let next = Span(
      first: rows.ids[range.lowerBound],
      last: range.upperBound == rows.ids.count ? nil : rows.ids[range.upperBound - 1])
    ruler.keepFrames(of: rows.ids[range])
    if next != span { span = next }
  }

  /// Lays out the rows a view opens with.
  func open(_ rows: AgentTranscriptRows, at place: AgentTranscriptScroll.Place) {
    if case .row(let id) = place, rows.ids.contains(id) { goal = id }
    lay(out: opening(rows, at: place), of: rows)
  }

  /// Lays out the end and goes there, wherever the view is: the app takes it there.
  func openEnd(_ rows: AgentTranscriptRows) {
    guard Self.isUsed else { return }
    goal = nil
    arrives = false
    kept = nil
    lay(out: opening(rows, at: .bottom), of: rows)
    scroller.moveToEnd()
  }

  /// The rows are drawn in another face.
  func forgetMeasures() {
    ruler.forgetMeasures()
    forgotten += 1
  }

  /// Sets out for a row, which `arrive` ends. One that is not laid out is, and is put in its place
  /// as soon as it is measured; for one that is, the scroll of the caller does.
  func head(for id: String, of rows: AgentTranscriptRows) {
    guard Self.isUsed, let index = rows.ids.firstIndex(of: id) else { return }
    goal = id
    arrives = false
    if laid(rows)?.contains(index) != true {
      lay(out: ruler.ending(at: index, of: rows), of: rows)
    }
  }

  func arrive(_ rows: AgentTranscriptRows, isPinned: Bool) {
    if let goal, rows.ids.contains(goal), ruler.frames[goal] == nil {
      arrives = true
      return
    }
    goal = nil
    if let reported { report(reported, of: rows, isPinned: isPinned) }
  }

  /// The scroll view moved, or its content or room changed.
  func report(_ geometry: AgentTranscriptGeometry, of rows: AgentTranscriptRows, isPinned: Bool) {
    guard Self.isUsed, geometry.containerHeight > 0 else { return }
    if let reported, reported.containerWidth != geometry.containerWidth { forgetMeasures() }
    let roomChanged = ruler.room != geometry.containerHeight
    reported = geometry
    ruler.room = geometry.containerHeight
    ruler.prune(to: rows)
    if let goal, rows.ids.contains(goal) {
      // The composer or a request took some of the viewport on the way.
      if roomChanged, let frame = ruler.frames[goal] { scroller.move(lowerEdgeTo: frame.maxY) }
      return
    }
    goal = nil
    guard var laid = self.laid(rows) else {
      let end = geometry.offsetY + geometry.containerHeight
      return lay(
        out: isPinned ? opening(rows, at: .bottom) : ruler.around(end, of: rows), of: rows)
    }
    lay(out: laid, of: rows)
    kept = ruler.firstInView(rows, laid, offset: geometry.offsetY).map { rows.ids[$0] }
    for _ in 0..<Self.changesPerReport {
      guard let next = ruler.next(rows, laid: laid, offset: geometry.offsetY, isPinned: isPinned),
        next != laid
      else { return }
      lay(out: next, of: rows)
      laid = next
    }
  }

  /// A row was laid out at `frame` of the content.
  func placed(_ id: String, at frame: CGRect) {
    let before = ruler.place(id, at: frame)
    if id == goal {
      scroller.move(lowerEdgeTo: frame.maxY)
      if arrives { goal = nil }
      arrives = false
    } else if id == kept, let before, before.minY != frame.minY {
      scroller.move(by: frame.minY - before.minY, from: reported?.offsetY)
    }
  }
}
