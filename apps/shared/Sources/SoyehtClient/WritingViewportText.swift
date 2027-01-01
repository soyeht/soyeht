import Foundation
import SoyehtProtocol

/// The text of the lines a writing viewport holds, and the offsets that name its lines. Every
/// writing surface edits one of these, so the Mac and iOS panes resolve a position, clamp a
/// selection and find a line the same way.
public struct WritingViewportText: Sendable {
  public internal(set) var source: String
  public internal(set) var firstLine: UInt32
  /// The page last taken.
  private var shown: String?
  /// How many times edits of the file had been given up when that page was taken.
  private(set) var discards = 0
  /// The revision of that page.
  private(set) var revision: UInt64 = 0
  /// The last jump (`EngineClient.editorNavigationTarget`) that landed, or that was made before
  /// this text existed.
  private var landed: String?
  private var hasLanding = false

  public init(source: String = "", firstLine: UInt32 = 0) {
    self.source = source
    self.firstLine = firstLine
  }

  /// Shows the page of `view` in place of the text, and returns `selection` where its lines now
  /// are: the start of the text when the page does not hold them, and `caret` then keeps the
  /// person's place. Nil when the text stays: it is that page already, or the page was read before
  /// the last key and does not have it. A new font or theme is no reason to take the page again.
  /// The caret lands at `target` once the page holds it (`landing`), also when the text stays. A
  /// caret on lines that another writer's change moved goes with them (`EditorFileView.lineMove`).
  @MainActor public mutating func take(
    _ view: EditorFileView, selection: NSRange, target: EditorNavigationTarget? = nil,
    caret: EditorCaretKeeper, in client: EngineClient
  ) -> NSRange? {
    guard let page = view.viewport else { return nil }
    caret.follow(view.file.fileId, in: client)
    // Also of a page drawn before: it may be what an Undo left, read again since.
    defer { client.drewWritingPage(view.file.fileId, revision: revision) }
    // A new view has no caret yet: it is where its first page starts.
    if shown == nil { (landed, firstLine) = (target?.id, page.fromLine) }
    let jump = target.flatMap { $0.id != landed && $0.fileId == view.file.fileId ? $0 : nil }
    // Left for the next page, the jump would take the caret from where the person then types.
    guard !holds(view) else {
      return jump.flatMap { land($0, in: typedPage(of: page, view), caret) }
    }
    guard caret.drawing(of: view.pageRead, isOnScreen: false) == .draws else { return nil }
    (shown, discards) = (Self.identity(view), view.textDiscards)
    revision = UInt64(page.file.revision) ?? 0
    let carried = caret.selections(
      in: page, previous: [selection], text: source, from: firstLine, lineMove: view.lineMove)
    source = EditorEditing.viewportText(page.lines)
    firstLine = page.fromLine
    return jump.flatMap { land($0, in: page, caret) } ?? carried.first
  }

  @MainActor private mutating func land(
    _ jump: EditorNavigationTarget, in page: FileReadResult, _ caret: EditorCaretKeeper
  ) -> NSRange? {
    guard let place = EditorViewportPaging.landing(jump, in: page) else { return nil }
    (landed, hasLanding) = (jump.id, true)
    caret.landed(on: line(utf16Offset: place.location))
    return place
  }

  /// `page`, which is on screen, with the text typed over it since.
  private func typedPage(of page: FileReadResult, _ view: EditorFileView) -> FileReadResult {
    let texts = source.components(separatedBy: "\n")
    return FileReadResult(
      file: view.file, source: page.source, fromLine: firstLine,
      toLine: firstLine + UInt32(texts.count),
      lines: texts.enumerated().map {
        EditorLine(line: firstLine + UInt32($0.offset), text: $0.element, highlights: [])
      })
  }

  /// Whether the text is the page of `view`.
  public func holds(_ view: EditorFileView) -> Bool { shown == Self.identity(view) }

  private static func identity(_ view: EditorFileView) -> String? {
    view.viewport.map { "\(view.pageIdentity):\($0.fromLine):\($0.toLine)" }
  }

  /// Whether the page last taken put the caret somewhere to be scrolled to. Asked once.
  public mutating func landing() -> Bool {
    defer { hasLanding = false }
    return hasLanding
  }

  /// The person put the caret where `range` starts, and that is its place in the file.
  @MainActor @discardableResult
  public func place(_ caret: EditorCaretKeeper, at range: NSRange) -> TextPosition? {
    let position = position(utf16Offset: range.location)
    caret.placed(on: position?.line)
    return position
  }

  /// Replaces `range` of `source` with `replacement`. Returns the edit to send to the engine and
  /// the offset just after the replacement, or nil, leaving the text as it was, when `range`
  /// does not lie in it.
  mutating func replace(
    _ range: NSRange, with replacement: String
  ) -> (edit: TextEdit, cursor: Int)? {
    let raw = source as NSString
    guard NSMaxRange(range) <= raw.length,
      let start = position(utf16Offset: range.location),
      let end = position(utf16Offset: NSMaxRange(range))
    else { return nil }
    source = raw.replacingCharacters(in: range, with: replacement)
    return (
      TextEdit(range: TextRange(start: start, end: end), text: replacement),
      range.location + replacement.utf16.count
    )
  }

  /// Whether `shown` is this text as it is stored: an accent of its own is not one on a letter.
  func isExactly(_ shown: String) -> Bool { (source as NSString).isEqual(to: shown) }

  /// The edit that makes this text `shown`, which a text view has with its caret at `caret`. Nil
  /// when `shown` is this text.
  func change(to shown: String, caret: Int) -> (range: NSRange, text: String)? {
    guard !isExactly(shown) else { return nil }
    let (old, new) = (Array(source.utf16), Array(shown.utf16))
    var (head, tail) = TextDifference.ends(source, shown)
    // Of equal letters the new one is that before the caret.
    while head > 0, new.count - tail > caret, old[old.count - 1 - tail] == new[new.count - 1 - tail]
    {
      (head, tail) = (head - 1, tail + 1)
    }
    (head, tail) = TextDifference.wholeCharacters((head, tail), source, shown)
    return (
      NSRange(location: head, length: old.count - tail - head),
      String(decoding: new[head..<(new.count - tail)], as: UTF16.self)
    )
  }

  /// What Backspace takes away at `selection`, or nil at the start of the text.
  public func deletion(at selection: NSRange) -> NSRange? {
    guard selection.length == 0 else { return selection }
    guard selection.location > 0, selection.location <= source.utf16.count else { return nil }
    return (source as NSString).rangeOfComposedCharacterSequence(at: selection.location - 1)
  }

  /// The document position of a UTF-16 offset into `source`.
  public func position(utf16Offset: Int) -> TextPosition? {
    EditorEditing.textPosition(text: source, viewportStartLine: firstLine, utf16Offset: utf16Offset)
  }

  /// `range` of `source` in the document.
  public func wireRange(_ range: NSRange) -> SoyehtProtocol.TextRange? {
    guard let start = position(utf16Offset: range.location),
      let end = position(utf16Offset: NSMaxRange(range))
    else { return nil }
    return TextRange(start: start, end: end)
  }

  /// The substring of `source` at `range`, or nil when `range` lies outside `source`.
  public func text(in range: NSRange) -> String? {
    let raw = source as NSString
    guard range.location != NSNotFound, NSMaxRange(range) <= raw.length else { return nil }
    return raw.substring(with: range)
  }

  /// The line holding a UTF-16 offset, or the first line when the offset is outside `source`.
  public func line(utf16Offset: Int) -> UInt32 {
    position(utf16Offset: utf16Offset)?.line ?? firstLine
  }

  /// `range` kept inside `source`; one that starts past it becomes its end, the nearest place.
  public func clamped(_ range: NSRange) -> NSRange {
    let length = source.utf16.count
    guard range.location != NSNotFound else { return NSRange(location: length, length: 0) }
    let start = min(range.location, length)
    return NSRange(location: start, length: min(range.length, length - start))
  }

  /// The UTF-16 range of the document lines `start` through `end` (without the last break).
  public func range(fromLine start: UInt32, throughLine end: UInt32) -> NSRange? {
    range(fromLine: start, throughLine: end, in: lineBounds())
  }

  /// Each screenplay element of `structure` (and any locally assumed line kinds) that the
  /// viewport holds, with its range in `source`, computed in one pass over `source`.
  public func elementRanges(
    in structure: WritingStructureResult,
    assumed: ScreenplayAssumedKinds = ScreenplayAssumedKinds()
  ) -> [(kind: ScreenplayElementKind, range: NSRange)] {
    let bounds = lineBounds()
    var ranges: [(kind: ScreenplayElementKind, range: NSRange)] = []
    ranges.reserveCapacity(structure.elements.count + assumed.kinds.count)
    for element in structure.elements {
      if assumed.isEmpty {
        if let range = range(
          fromLine: element.startLine, throughLine: element.endLine, in: bounds)
        {
          ranges.append((element.kind, range))
        }
      } else {
        appendUnassumedRanges(of: element, assumed: assumed, bounds: bounds, into: &ranges)
      }
    }
    for line in assumed.kinds.keys.sorted() {
      if let kind = assumed.kind(at: line),
        let range = range(fromLine: line, throughLine: line, in: bounds)
      {
        ranges.append((kind, range))
      }
    }
    return ranges
  }

  /// The range of every line of `structure` that has alternate takes and is in the viewport.
  public func variantRanges(in structure: WritingStructureResult) -> [NSRange] {
    let bounds = lineBounds()
    return structure.variants.compactMap {
      range(fromLine: $0.line, throughLine: $0.line, in: bounds)
    }
  }

  /// The UTF-16 range of every non-empty line except `activeLine`, for the focus mode that
  /// dims what the person is not writing.
  public func inactiveLineRanges(activeLine: UInt32) -> [NSRange] {
    let active: Int? = activeLine >= firstLine ? Int(activeLine - firstLine) : nil
    var ranges: [NSRange] = []
    for (index, bound) in lineBounds().enumerated() where index != active {
      let length = bound.end - bound.start
      if length > 0 { ranges.append(NSRange(location: bound.start, length: length)) }
    }
    return ranges
  }

  /// Start and end UTF-16 offsets of each line in `source` (without its trailing `\n`), in one
  /// pass over `source.utf16`.
  private func lineBounds() -> [(start: Int, end: Int)] {
    var bounds: [(start: Int, end: Int)] = []
    var lineStart = 0
    var offset = 0
    for unit in source.utf16 {
      if unit == 10 {
        bounds.append((lineStart, offset))
        lineStart = offset + 1
      }
      offset += 1
    }
    bounds.append((lineStart, offset))
    return bounds
  }

  private func range(
    fromLine start: UInt32, throughLine end: UInt32, in bounds: [(start: Int, end: Int)]
  ) -> NSRange? {
    guard end >= start, end >= firstLine else { return nil }
    let localStart = Int(max(start, firstLine) - firstLine)
    let localEnd = Int(end - firstLine)
    guard localStart < bounds.count else { return nil }
    let clampedEnd = min(localEnd, bounds.count - 1)
    let location = bounds[localStart].start
    let length = bounds[clampedEnd].end - location
    return NSRange(location: location, length: max(0, length))
  }

  private func appendUnassumedRanges(
    of element: ScreenplayElement, assumed: ScreenplayAssumedKinds,
    bounds: [(start: Int, end: Int)],
    into ranges: inout [(kind: ScreenplayElementKind, range: NSRange)]
  ) {
    guard element.startLine <= element.endLine else { return }
    var runStart: UInt32?
    for line in element.startLine...element.endLine {
      if assumed.kind(at: line) == nil {
        if runStart == nil { runStart = line }
      } else if let start = runStart {
        if let range = range(fromLine: start, throughLine: line - 1, in: bounds) {
          ranges.append((element.kind, range))
        }
        runStart = nil
      }
    }
    if let start = runStart,
      let range = range(fromLine: start, throughLine: element.endLine, in: bounds)
    {
      ranges.append((element.kind, range))
    }
  }

  /// `lineRange` without its trailing line breaks.
  public func contentRange(ofLine lineRange: NSRange) -> NSRange {
    let raw = source as NSString
    var length = lineRange.length
    while length > 0 {
      let value = raw.character(at: lineRange.location + length - 1)
      if value != 10 && value != 13 { break }
      length -= 1
    }
    return NSRange(location: lineRange.location, length: length)
  }

  /// The UTF-16 range of the line holding `location`, with its breaks removed.
  public func contentRange(atLocation location: Int) -> NSRange {
    let raw = source as NSString
    let lineRange = raw.lineRange(for: NSRange(location: min(location, raw.length), length: 0))
    return contentRange(ofLine: lineRange)
  }

  /// The UTF-16 range covering the full lines touched by `range`, without the trailing break.
  public func lineSpan(covering range: NSRange) -> NSRange {
    let raw = source as NSString
    guard raw.length > 0 else { return NSRange(location: 0, length: 0) }
    let clamped = self.clamped(range)
    let startLine = raw.lineRange(for: NSRange(location: clamped.location, length: 0))
    let endLocation = min(NSMaxRange(clamped), raw.length)
    let endLine = raw.lineRange(for: NSRange(location: endLocation, length: 0))
    let span = NSRange(
      location: startLine.location, length: NSMaxRange(endLine) - startLine.location)
    return contentRange(ofLine: span)
  }

  /// The substring of `page` at `range`, or nil when `range` lies outside `page` or its columns.
  public static func text(
    in range: SoyehtProtocol.TextRange, of page: FileReadResult
  ) -> String? {
    let (start, end) = (range.start, range.end)
    guard start.line <= end.line, start.line >= page.fromLine, end.line < page.toLine else {
      return nil
    }
    let first = Int(start.line - page.fromLine)
    let last = Int(end.line - page.fromLine)
    guard last < page.lines.count else { return nil }
    if first == last {
      let raw = page.lines[first].text as NSString
      let (from, to) = (Int(start.column), Int(end.column))
      guard from <= to, to <= raw.length else { return nil }
      return raw.substring(with: NSRange(location: from, length: to - from))
    }
    let headRaw = page.lines[first].text as NSString
    let tailRaw = page.lines[last].text as NSString
    guard Int(start.column) <= headRaw.length, Int(end.column) <= tailRaw.length else {
      return nil
    }
    var parts = [headRaw.substring(from: Int(start.column))]
    if first + 1 < last {
      for idx in (first + 1)..<last { parts.append(page.lines[idx].text) }
    }
    parts.append(tailRaw.substring(to: Int(end.column)))
    return parts.joined(separator: "\n")
  }

  static func isCollapsed(_ range: SoyehtProtocol.TextRange) -> Bool {
    range.start.line == range.end.line && range.start.column == range.end.column
  }

  /// The text checked before formatting `range`: the selection itself, or the full line when
  /// `range` is collapsed so a shifted line still fails the stale-text check.
  public func formatTarget(in range: NSRange) -> String? {
    guard range.length == 0 else { return text(in: range) }
    guard range.location != NSNotFound, range.location <= source.utf16.count else { return nil }
    return text(in: contentRange(atLocation: range.location))
  }

  /// The text checked before formatting `range`: the selection itself, or the full line when
  /// `range` is collapsed so a shifted line still fails the stale-text check.
  static func formatTarget(
    _ range: SoyehtProtocol.TextRange, of page: FileReadResult
  ) -> String? {
    guard isCollapsed(range) else { return text(in: range, of: page) }
    guard text(in: range, of: page) != nil else { return nil }
    return page.lines[Int(range.start.line - page.fromLine)].text
  }
}
