import CoreGraphics

/// What the layout has to know of a transcript's rows, in their order: who they are, and the least
/// lines each draws, asked only for a row that was never measured (none for a row that draws
/// nothing).
struct AgentTranscriptRows {
  let ids: [String]
  let lines: (Int) -> Int
}

/// Which rows of a transcript are laid out: those in view and a margin beyond each edge, so that
/// what a pane costs follows its screen and not the length of its conversation. The others leave
/// the space they were measured to take, or are estimated to. It is a rule without a view: the
/// frames are told to it, and `AgentTranscriptLayout` draws what it says.
struct AgentTranscriptRuler {
  /// How far beyond each edge of the viewport rows are laid out, in viewports. More are added when
  /// half of it is left, and dropped when a viewport more than it is laid out: a small scroll back
  /// and forth changes nothing.
  static let margin: CGFloat = 1
  /// An estimate, and no more: of a line of text and what stands around the lines of a row. It is
  /// put right the moment the row is laid out, and until then only the scroll bar speaks of it.
  private static let lineHeight: CGFloat = 17
  private static let rowHeight: CGFloat = 20

  /// The height of the viewport; until the scroll view reports, that of a tall pane.
  var room: CGFloat = 900
  /// Where each row that is laid out is in the content, which a scroll does not change.
  private(set) var frames: [String: CGRect] = [:]
  /// Where the rows are that were let go of and are still drawn.
  private var leaving: [String: CGRect] = [:]
  /// The heights of the rows measured so far, and of the others as estimated.
  private(set) var heights: [String: CGFloat] = [:]
  private(set) var estimates: [String: CGFloat] = [:]

  /// Records where a row was laid out; returns where it was before.
  mutating func place(_ id: String, at frame: CGRect) -> CGRect? {
    heights[id] = frame.height
    return frames.updateValue(frame, forKey: id)
  }

  /// Lets go of the rows that are no longer to be laid out. One that is asked for again before the
  /// others are drawn never left the screen: it does not say again where it is.
  mutating func keepFrames(of ids: some Sequence<String>) {
    let laid = Set(ids)
    let known = frames.merging(leaving) { now, _ in now }
    frames = known.filter { laid.contains($0.key) }
    leaving = known.filter { !laid.contains($0.key) }
  }

  /// The rows laid out are drawn: the others have left, and will say where they are if they return.
  mutating func forgetLeaving() { leaving = [:] }

  /// Another width or face: only the rows laid out are measured again, so the others go back to an
  /// estimate, and so does one that is let go of before it was.
  mutating func forgetMeasures() {
    heights = [:]
    estimates = [:]
  }

  /// Lets go of what it knows of rows the transcript no longer has, once it knows of more rows
  /// than there are: an agent works for days, and its older rows are let go of.
  mutating func prune(to rows: AgentTranscriptRows) {
    guard max(heights.count, estimates.count) > rows.ids.count else { return }
    let held = Set(rows.ids)
    heights = heights.filter { held.contains($0.key) }
    estimates = estimates.filter { held.contains($0.key) }
  }

  /// A row's height with the spacing after it.
  private mutating func height(_ rows: AgentTranscriptRows, _ index: Int) -> CGFloat {
    let id = rows.ids[index]
    if let height = heights[id] ?? frames[id]?.height ?? estimates[id] {
      return height == 0 ? 0 : height + PaneInteriorMetrics.stackSpacing
    }
    let lines = rows.lines(index)
    let estimate = lines == 0 ? 0 : CGFloat(lines) * Self.lineHeight + Self.rowHeight
    estimates[id] = estimate
    return estimate == 0 ? 0 : estimate + PaneInteriorMetrics.stackSpacing
  }

  private mutating func height(_ rows: AgentTranscriptRows, _ range: Range<Int>) -> CGFloat {
    range.reduce(0) { $0 + height(rows, $1) }
  }

  /// The space that stands for rows that are not laid out: none without rows.
  mutating func space(_ rows: AgentTranscriptRows, _ range: Range<Int>) -> CGFloat {
    max(0, height(rows, range) - PaneInteriorMetrics.stackSpacing)
  }

  /// The rows from the first to the last whose place is known.
  func measured(_ rows: AgentTranscriptRows) -> Range<Int>? {
    guard let first = rows.ids.firstIndex(where: { frames[$0] != nil }),
      let last = rows.ids.lastIndex(where: { frames[$0] != nil })
    else { return nil }
    return first..<last + 1
  }

  /// The rows to lay out for a viewport whose lower edge is at the end of the row at `last`.
  mutating func ending(at last: Int, of rows: AgentTranscriptRows) -> Range<Int> {
    reach(rows, last + 1..<last + 1, above: room * (1 + Self.margin), below: room * Self.margin)
  }

  /// `range` and the rows it takes to fill `above` and `below` it.
  private mutating func reach(
    _ rows: AgentTranscriptRows, _ range: Range<Int>, above: CGFloat, below: CGFloat
  ) -> Range<Int> {
    var (low, high) = (range.lowerBound, range.upperBound)
    var points = above
    while low > 0, points > 0 {
      low -= 1
      points -= height(rows, low)
    }
    points = below
    while high < rows.ids.count, points > 0 {
      points -= height(rows, high)
      high += 1
    }
    return low..<high
  }

  /// The first row in view, of those laid out.
  func firstInView(_ rows: AgentTranscriptRows, _ laid: Range<Int>, offset: CGFloat) -> Int? {
    laid.first {
      frames[rows.ids[$0]].map { $0.maxY > offset && $0.minY < offset + room } ?? false
    }
  }

  /// The rows to lay out next, with the viewport at `offset`; `nil` when those laid out will do.
  /// While a row laid out is in view, rows are added or let go of beyond one edge at a time, and
  /// those in view stay. A pinned transcript gets the rows at its end, and a view that jumped to
  /// where none is laid out those around it, whatever was laid out before.
  mutating func next(
    _ rows: AgentTranscriptRows, laid: Range<Int>, offset: CGFloat, isPinned: Bool
  ) -> Range<Int>? {
    guard !rows.ids.isEmpty, !laid.isEmpty else { return nil }
    if isPinned {
      let want = ending(at: rows.ids.count - 1, of: rows)
      let spare = laid.lowerBound..<max(laid.lowerBound, want.lowerBound)
      let keeps = laid.upperBound == rows.ids.count && want.lowerBound >= laid.lowerBound
      return keeps && height(rows, spare) <= room ? nil : want
    }
    let end = offset + room
    let measured = laid.compactMap { frames[rows.ids[$0]] }
    // Moved again before the rows asked for last were measured, the view may be past them all, and
    // once they are nothing has to report again: the estimates say where it is.
    guard let top = measured.first?.minY, let bottom = measured.last?.maxY, end >= top,
      offset <= bottom, let first = firstInView(rows, laid, offset: offset),
      let last = laid.last(where: { frames[rows.ids[$0]].map { $0.minY < end } ?? false }),
      first <= last, let head = frames[rows.ids[first]], let foot = frames[rows.ids[last]]
    else { return around(end, of: rows) }
    // Counted from the edges of the viewport, whatever part of the first and last row is in view:
    // of a row taller than the viewport the part beyond the edge is margin, the rest is not.
    let margin = room * Self.margin
    let want = reach(
      rows, first..<last + 1, above: margin - (offset - head.minY),
      below: margin - (foot.maxY - end))
    if want.lowerBound < laid.lowerBound, offset - top < margin / 2 {
      return want.lowerBound..<laid.upperBound
    }
    if want.upperBound > laid.upperBound, bottom - end < margin / 2 {
      return laid.lowerBound..<want.upperBound
    }
    if want.lowerBound > laid.lowerBound,
      height(rows, laid.lowerBound..<want.lowerBound) > room
    {
      return want.lowerBound..<laid.upperBound
    }
    if want.upperBound < laid.upperBound,
      height(rows, want.upperBound..<laid.upperBound) > room
    {
      return laid.lowerBound..<want.upperBound
    }
    return nil
  }

  /// The rows for a viewport whose lower edge is at `y`, as far as the estimates say.
  mutating func around(_ y: CGFloat, of rows: AgentTranscriptRows) -> Range<Int> {
    ending(at: estimatedRow(rows, at: y), of: rows)
  }

  /// The row estimated to be at `y`: where a drag of the scroll bar lands among rows that are not
  /// laid out.
  private mutating func estimatedRow(_ rows: AgentTranscriptRows, at y: CGFloat) -> Int {
    var bottom: CGFloat = 0
    for index in rows.ids.indices {
      bottom += height(rows, index)
      if bottom >= y { return index }
    }
    return rows.ids.count - 1
  }
}
