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
  /// How often the layout looks again by itself after a report of the scroll view.
  private static let looksPerReport = 4

  private var span: Span?
  /// How often the heights were forgotten: the space of the rows not laid out is another then,
  /// though the same rows are.
  private var forgotten = 0
  /// How often the rows were asked again where they are (`TranscriptRowPlace`).
  private(set) var asked = 0
  @ObservationIgnored private var ruler = AgentTranscriptRuler()
  /// The first row in view, which must not move when what is above it changes.
  @ObservationIgnored private var kept: String?
  /// The row the transcript is on its way to, whose lower edge is put at the viewport's.
  @ObservationIgnored private var goal: String? {
    didSet { if goal == nil { isOpening = false } }
  }
  /// The view opens at that row and was not put there yet (`openAtGoal`).
  @ObservationIgnored private var isOpening = false
  @ObservationIgnored private var wasOpened = false
  /// `arrive` was called before the view was opened, before that row was measured, or before the
  /// scroll view had said where it is: the way ends once all are known.
  @ObservationIgnored private var arrives = false
  @ObservationIgnored private var reported: AgentTranscriptGeometry?
  /// Whether the transcript followed its end at the last report.
  @ObservationIgnored private var wasPinned = false
  /// The rows as last drawn, and whether others were asked for since.
  @ObservationIgnored private var drawn: AgentTranscriptRows?
  @ObservationIgnored private var awaitsDraw = false
  /// The rows were asked where they are: the first answer has the layout look again.
  @ObservationIgnored private var awaitsPlaces = false
  @ObservationIgnored private var looks = 0
  @ObservationIgnored let scroller = TranscriptScroller()

  /// Where the rows are that are laid out, and what is known of their heights.
  var frames: [String: CGRect] { ruler.frames }
  var heights: [String: CGFloat] { ruler.heights }

  /// The rows to lay out. A view that has laid none out yet opens at `place`, and so does one that
  /// has none of them left. Before macOS 15, which the app does not run on, the scroll view
  /// does not say where it is, and every row is laid out. It is asked by the view as it draws them.
  func rows(_ rows: AgentTranscriptRows, from place: AgentTranscriptScroll.Place) -> Range<Int> {
    guard #available(macOS 15, iOS 18, *) else { return 0..<rows.ids.count }
    drawn = rows
    ruler.forgetLeaving()
    if awaitsDraw {
      awaitsDraw = false
      Task { look() }
    }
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
    guard next != span else { return }
    span = next
    awaitsDraw = true
  }

  /// Looks once more, in the turn after the rows asked for were drawn. Their heights can leave the
  /// viewport without a row and the content as high as it was, and then the scroll view reports
  /// nothing; and a row that has not said where it is would not be found in view.
  private func look() {
    guard !awaitsDraw, goal == nil, looks > 0, let drawn, var now = reported,
      let laid = self.laid(drawn)
    else { return }
    looks -= 1
    if drawn.ids[laid].contains(where: { ruler.frames[$0] == nil }) {
      awaitsPlaces = true
      asked += 1
      return
    }
    now.offsetY = scroller.offset ?? now.offsetY
    take(now, of: drawn, isPinned: wasPinned)
  }

  /// Lays out the rows a view opens with.
  func open(_ rows: AgentTranscriptRows, at place: AgentTranscriptScroll.Place) {
    wasOpened = true
    if case .row(let id) = place, rows.ids.contains(id) {
      goal = id
      isOpening = true
      kept = nil
    } else {
      arrives = false
    }
    lay(out: opening(rows, at: place), of: rows)
    openAtGoal()
  }

  /// Puts a view that opens higher up at its row, in the layout that makes it. The row is measured,
  /// asked for and in a scroll view of its full height in no fixed order, so each of the three
  /// comes here. The layout asks the scroll view itself where it is: SwiftUI may have said so
  /// before the row was asked for, and says it again only once that changes, which it may never do.
  /// The trip goes on until `arrive`, for the composer that takes its room, or until the person
  /// scrolls. An `arrive` that came first ends it in the next turn: this is part of a layout.
  func openAtGoal() {
    guard isOpening, let goal, drawn?.ids.contains(goal) == true,
      let frame = ruler.frames[goal], !scroller.isOnItsWay, var now = scroller.geometry,
      now.containerHeight > 0, now.contentHeight >= frame.maxY
    else { return }
    isOpening = false
    scroller.move(lowerEdgeTo: frame.maxY)
    // SwiftUI still says this move when it said an earlier place.
    if reported == nil { scroller.movesAreReported() }
    now.offsetY = scroller.offset ?? now.offsetY
    now.containerWidth = reported?.containerWidth ?? now.containerWidth
    reported = now
    ruler.room = now.containerHeight
    looks = Self.looksPerReport
    guard arrives else { return }
    arrives = false
    Task { if self.goal == goal, let drawn = self.drawn { arrive(drawn, isPinned: false) } }
  }

  /// Lays out the end and goes there, wherever the view is: the app takes it there.
  func openEnd(_ rows: AgentTranscriptRows) {
    guard Self.isUsed else { return }
    goal = nil
    arrives = false
    kept = nil
    wasPinned = true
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
    isOpening = false
    arrives = false
    if laid(rows)?.contains(index) != true {
      lay(out: ruler.ending(at: index, of: rows), of: rows)
    }
  }

  /// The person scrolls by a page, which ends a trip under way. The report it brings lays out the
  /// rows there.
  func page(up: Bool) {
    goal = nil
    arrives = false
    scroller.page(up: up)
  }

  /// Ends the way to the row once the view is there. The row may have been measured before there
  /// was a scroll view to move, and the scroll view gets the height of its content a turn after the
  /// rows are measured: ended before, the rows would be laid out where the view happens to be. It
  /// asks again for at most `turns`.
  func arrive(_ rows: AgentTranscriptRows, isPinned: Bool, turns: Int = 8) {
    if !wasOpened, goal == nil { arrives = true }
    if let id = goal, rows.ids.contains(id) {
      guard let frame = ruler.frames[id], reported != nil, scroller.offset != nil else {
        arrives = true
        return
      }
      scroller.move(lowerEdgeTo: frame.maxY)
      if scroller.isOnItsWay, turns > 0 {
        Task { if goal == id { arrive(rows, isPinned: isPinned, turns: turns - 1) } }
        return
      }
    }
    goal = nil
    guard var now = reported else { return }
    now.offsetY = scroller.offset ?? now.offsetY
    report(now, of: rows, isPinned: isPinned)
  }

  /// The scroll view moved, or its content or room changed. A scroll of the person ends a trip.
  func report(
    _ geometry: AgentTranscriptGeometry, of rows: AgentTranscriptRows, isPinned: Bool,
    byPerson: Bool = false
  ) {
    guard Self.isUsed, geometry.containerHeight > 0 else { return }
    if byPerson {
      goal = nil
      arrives = false
    }
    looks = Self.looksPerReport
    take(geometry, of: rows, isPinned: isPinned)
  }

  private func take(
    _ geometry: AgentTranscriptGeometry, of rows: AgentTranscriptRows, isPinned: Bool
  ) {
    wasPinned = isPinned
    if let reported, reported.containerWidth != geometry.containerWidth { forgetMeasures() }
    let roomChanged = reported == nil || ruler.room != geometry.containerHeight
    reported = geometry
    ruler.room = geometry.containerHeight
    ruler.prune(to: rows)
    if let goal, rows.ids.contains(goal) {
      // The composer or a request took some of the viewport on the way.
      if isOpening {
        openAtGoal()
      } else if roomChanged, let frame = ruler.frames[goal] {
        scroller.move(lowerEdgeTo: frame.maxY)
      }
      if arrives, ruler.frames[goal] != nil {
        arrives = false
        arrive(rows, isPinned: isPinned)
      }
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
    if awaitsPlaces {
      awaitsPlaces = false
      Task { look() }
    }
    if id == goal, isOpening {
      openAtGoal()
      // The scroll view can get the height of its content a turn after the rows are measured.
      if isOpening, scroller.geometry != nil { Task { openAtGoal() } }
    } else if id == goal {
      scroller.move(lowerEdgeTo: frame.maxY)
      guard arrives, reported != nil, scroller.offset != nil else { return }
      arrives = false
      if scroller.isOnItsWay {
        Task { if goal == id { goal = nil } }
      } else {
        goal = nil
      }
    } else if id == kept, let before, before.minY != frame.minY {
      scroller.move(by: frame.minY - before.minY, from: reported?.offsetY)
    }
  }
}
