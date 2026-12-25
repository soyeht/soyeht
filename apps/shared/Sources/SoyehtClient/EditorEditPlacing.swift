import SoyehtProtocol

/// Lines that have another number in the page that replaced the text on screen: another writer
/// added or removed lines above them. A view moves its caret with them (contract 09, item 14a).
public struct EditorLineMove: Equatable, Sendable {
  /// The page that has them there (`EditorFileView.pageRead`).
  let page: UInt64
  /// The first of them, as the text on screen numbered it.
  let from: UInt32
  let by: Int

  func moved(_ place: TextPosition) -> TextPosition {
    guard place.line >= from else { return place }
    return TextPosition(line: UInt32(clamping: Int(place.line) + by), column: place.column)
  }
}

/// The moves a view followed: each is made once, on the text that was on screen before its page.
struct EditorLineMoves {
  private var followed: UInt64 = 0

  /// `move` when the view has not made it yet.
  func pending(_ move: EditorLineMove?) -> EditorLineMove? {
    move.flatMap { $0.page > followed ? $0 : nil }
  }

  /// The same, for a view that makes it now.
  mutating func take(_ move: EditorLineMove?) -> EditorLineMove? {
    guard let move = pending(move) else { return nil }
    followed = move.page
    return move
  }
}

/// Where the lines of a text are in the one that another writer made of it. Both are pages, so
/// what is outside them is not known.
struct EditorTextChange {
  private let old: FileReadResult
  private let new: FileReadResult
  /// How many lines the new text has more.
  let by: Int
  /// The lines before it have the same number and the same text, from the top of the pages.
  private let head: UInt32
  /// The lines from it on have the same text `by` lines further down, to the end of the pages.
  let tail: UInt32

  init(from old: FileReadResult, to new: FileReadResult) {
    let by = Int(new.file.lineCount) - Int(old.file.lineCount)
    let top = max(old.fromLine, new.fromLine)
    var head = top
    while let line = old.text(of: Int(head)), line == new.text(of: Int(head)) { head += 1 }
    var tail = UInt32(clamping: min(Int(old.toLine), Int(new.toLine) - by))
    while tail > 0, let line = old.text(of: Int(tail) - 1),
      line == new.text(of: Int(tail) - 1 + by)
    { tail -= 1 }
    (self.old, self.new, self.by, self.head, self.tail) = (old, new, by, head, tail)
  }

  /// How far `lines` moved; nil when that is not sure: one of them changed, the change is among
  /// them, or both the text above them and the text below them are as they were while the number
  /// of lines is not.
  func shift(of lines: ClosedRange<UInt32>) -> Int? {
    let top = max(old.fromLine, new.fromLine)
    let end = UInt32(clamping: min(Int(old.toLine), Int(new.toLine) - by))
    let above = lines.lowerBound >= top && lines.upperBound < head
    let below = lines.lowerBound >= tail && lines.upperBound < end
    guard above != below || (above && by == 0) else { return nil }
    let seenToStart = old.fromLine == 0 && new.fromLine == 0
    let seenToEnd = old.toLine == old.file.lineCount && new.toLine == new.file.lineCount
    if above, seenToStart || isOnlyPlace(of: top...lines.upperBound, movedBy: 0) { return 0 }
    if below, seenToEnd || isOnlyPlace(of: lines.lowerBound...(end - 1), movedBy: by) { return by }
    return nil
  }

  /// Whether `lines` are nowhere else in the new page. The text goes on outside the pages, and
  /// lines such as a lone brace look the same in many places.
  private func isOnlyPlace(of lines: ClosedRange<UInt32>, movedBy shift: Int) -> Bool {
    let (first, last) = (Int(lines.lowerBound), Int(lines.upperBound))
    let lowest = Int(new.fromLine) - first
    let moves = lowest...max(lowest, Int(new.toLine) - 1 - last)
    return !moves.contains { move in
      move != shift && (first...last).allSatisfy { old.text(of: $0) == new.text(of: $0 + move) }
    }
  }
}

extension FileReadResult {
  fileprivate func text(of line: Int) -> String? {
    let index = line - Int(fromLine)
    return lines.indices.contains(index) ? lines[index].text : nil
  }
}

extension EditorWriteQueue {
  /// The queue with the edits the engine refused on their old text put on `read`, the text it has
  /// now, and the lines on screen that moved; nil when the place of one is not sure.
  func placed(on read: FileReadResult) -> (queue: EditorWriteQueue, from: UInt32, by: Int)? {
    guard var typedOn = page else { return nil }
    for batch in batches[..<acknowledged] {
      guard let made = typedOn.applying(batch.edits, allInside: false) else { return nil }
      typedOn = made
    }
    guard let (lines, added) = unacknowledgedLines else { return nil }
    let change = EditorTextChange(from: typedOn, to: read)
    guard let shift = change.shift(of: lines) else { return nil }
    var queue = self
    queue.place(on: read, movedBy: shift)
    guard queue.shown(in: read) != nil else { return nil }
    // Edits above the change moved the lines below it on screen already.
    let from =
      change.tail > lines.lowerBound
      ? Int(max(change.tail, lines.upperBound + 1)) + added : Int(change.tail)
    return (queue, UInt32(clamping: from), change.by)
  }

  /// The lines of the text before the unacknowledged edits that these change, and how many lines
  /// they add to it.
  private var unacknowledgedLines: (lines: ClosedRange<UInt32>, added: Int)? {
    var lines: (first: Int, last: Int)?
    var added = 0
    for batch in unacknowledgedEdits {
      for edit in FileReadResult.lastFirst(batch) {
        let (start, end) = (Int(edit.range.start.line), Int(edit.range.end.line))
        let more = edit.text.components(separatedBy: "\n").count - 1 - (end - start)
        lines = (min(lines?.first ?? start, start), max(lines?.last ?? end, end) + more)
        added += more
      }
    }
    // The last line is one of the text after the edits.
    guard let lines, lines.last - added >= lines.first else { return nil }
    return (UInt32(clamping: lines.first)...UInt32(clamping: lines.last - added), added)
  }
}
