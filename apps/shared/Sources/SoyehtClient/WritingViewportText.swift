import Foundation
import SoyehtProtocol

/// The text of the lines a writing viewport holds, and the offsets that name its lines. Every
/// writing surface edits one of these, so the Mac and iOS panes resolve a position, clamp a
/// selection and find a line the same way.
public struct WritingViewportText: Sendable {
  public internal(set) var source: String
  public internal(set) var firstLine: UInt32
  /// The caret's place in the document while `source` does not hold its line: the page is full,
  /// and an edit pushed the line past it. Nothing is typed until the person puts the caret
  /// somewhere, since the end of the text, where it is drawn, is not where they left it.
  public private(set) var away: TextPosition?
  private var edits = EditorPageEdits()
  /// The page last taken, and the file it is of.
  private var shown: String?
  private var fileId: String?
  /// How many times edits of the file had been given up when that page was taken.
  private(set) var discards = 0
  /// The last jump (`EngineClient.editorNavigationTarget`) that landed, or that was made before
  /// this text existed.
  private var landed: String?
  private var hasLanding = false

  public init(source: String = "", firstLine: UInt32 = 0) {
    self.source = source
    self.firstLine = firstLine
  }

  /// Shows the page of `view` in place of the text, and returns `selection` where its lines now
  /// are. Nil when the text stays: it is that page already, or the page was read before the last
  /// key and does not have it. A new font or theme is no reason to take the page again.
  /// The caret lands at `target` once the page holds it (`landing`), also when the text stays.
  public mutating func take(
    _ view: EditorFileView, selection: NSRange, target: EditorNavigationTarget? = nil
  ) -> NSRange? {
    guard let page = view.viewport else { return nil }
    if fileId != view.file.fileId { (fileId, edits) = (view.file.fileId, EditorPageEdits()) }
    let identity = "\(view.pageIdentity):\(page.fromLine):\(page.toLine)"
    if shown == nil { landed = target?.id }
    let jump = target.flatMap { $0.id != landed && $0.fileId == fileId ? $0 : nil }
    // Left for the next page, the jump would take the caret from where the person then types.
    guard identity != shown else { return jump.flatMap { land($0, in: typedPage(of: page, view)) } }
    guard edits.drawing(of: view.pageRead, isOnScreen: false) == .draws else { return nil }
    (shown, discards) = (identity, view.textDiscards)
    let carried = show(page, selection: selection)
    return jump.flatMap { land($0, in: page) } ?? carried
  }

  private mutating func land(_ jump: EditorNavigationTarget, in page: FileReadResult) -> NSRange? {
    guard let place = EditorViewportPaging.landing(jump, in: page) else { return nil }
    (landed, hasLanding, away) = (jump.id, true, nil)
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

  /// Whether the page last taken put the caret somewhere to be scrolled to. Asked once.
  public mutating func landing() -> Bool {
    defer { hasLanding = false }
    return hasLanding
  }

  /// The text was edited over `page`, the one the client holds (`EditorFileView.pageRead`).
  mutating func edited(over page: UInt64?) { edits.edited(over: page) }

  /// Shows `viewport` in place of the text, and returns `selection` where its lines now are, or
  /// the end of the text when the viewport does not hold them (`away`).
  mutating func show(_ viewport: FileReadResult, selection: NSRange) -> NSRange {
    let caret = away ?? position(utf16Offset: selection.location)
    let carried =
      away == nil
      ? EditorDisplayWindow.carried([selection], text: source, from: firstLine, into: viewport)
      : nil
    source = EditorEditing.viewportText(viewport.lines)
    firstLine = viewport.fromLine
    if let range = carried?.first { return range }
    let offset = caret.flatMap { EditorViewportPaging.localOffset($0, in: viewport) }
    away = offset == nil ? caret ?? TextPosition(line: .max, column: 0) : nil
    return NSRange(location: offset ?? source.utf16.count, length: 0)
  }

  /// The person clicked: wherever the caret is drawn now, they put it there.
  public mutating func placed() { away = nil }

  /// The text view has its selection at `range`. Off the end, the person put it there. Returns
  /// where the selection starts in the file.
  @discardableResult
  public mutating func selected(_ range: NSRange) -> TextPosition? {
    if away != nil, range.location != source.utf16.count { away = nil }
    return position(utf16Offset: range.location)
  }

  /// Replaces `range` of `source` with `replacement`. Returns the edit to send to the engine and
  /// the offset just after the replacement, or nil, leaving the text as it was, when `range`
  /// does not lie in it or the caret is `away`.
  mutating func replace(
    _ range: NSRange, with replacement: String
  ) -> (edit: TextEdit, cursor: Int)? {
    let raw = source as NSString
    guard away == nil, NSMaxRange(range) <= raw.length,
      let start = position(utf16Offset: range.location),
      let end = position(utf16Offset: NSMaxRange(range))
    else { return nil }
    source = raw.replacingCharacters(in: range, with: replacement)
    return (
      TextEdit(range: TextRange(start: start, end: end), text: replacement),
      range.location + replacement.utf16.count
    )
  }

  /// The document position of a UTF-16 offset into `source`.
  public func position(utf16Offset: Int) -> TextPosition? {
    EditorEditing.textPosition(text: source, viewportStartLine: firstLine, utf16Offset: utf16Offset)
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

  /// The UTF-16 offset where a document line starts, if the viewport holds it.
  public func utf16Location(ofLine line: UInt32) -> Int? {
    guard line >= firstLine else { return nil }
    let relative = Int(line - firstLine)
    let lines = source.components(separatedBy: "\n")
    guard relative < lines.count else { return nil }
    return lines.prefix(relative).reduce(0) { $0 + $1.utf16.count + 1 }
  }

  /// The UTF-16 range of the document lines `start` through `end` (without the last break).
  public func range(fromLine start: UInt32, throughLine end: UInt32) -> NSRange? {
    guard start >= firstLine, end >= start else { return nil }
    let lines = source.components(separatedBy: "\n")
    let localStart = Int(start - firstLine)
    let localEnd = Int(end - firstLine)
    guard localStart < lines.count else { return nil }
    let clampedEnd = min(localEnd, lines.count - 1)
    let location = lines.prefix(localStart).reduce(0) { $0 + $1.utf16.count + 1 }
    let length = lines[localStart...clampedEnd].reduce(0) { $0 + $1.utf16.count + 1 } - 1
    return NSRange(location: location, length: max(0, length))
  }

  /// Each screenplay element of `structure` that the viewport holds, with its range in `source`.
  public func elementRanges(
    in structure: WritingStructureResult
  ) -> [(kind: ScreenplayElementKind, range: NSRange)] {
    structure.elements.compactMap { element in
      range(fromLine: element.startLine, throughLine: element.endLine).map { (element.kind, $0) }
    }
  }

  /// The range of every line of `structure` that has alternate takes and is in the viewport.
  public func variantRanges(in structure: WritingStructureResult) -> [NSRange] {
    structure.variants.compactMap { range(fromLine: $0.line, throughLine: $0.line) }
  }

  /// The UTF-16 range of every non-empty line except `activeLine`, for the focus mode that
  /// dims what the person is not writing.
  public func inactiveLineRanges(activeLine: UInt32) -> [NSRange] {
    guard activeLine >= firstLine else { return [] }
    let active = Int(activeLine - firstLine)
    var location = 0
    var ranges: [NSRange] = []
    for (index, line) in source.components(separatedBy: "\n").enumerated() {
      if index != active, !line.isEmpty {
        ranges.append(NSRange(location: location, length: line.utf16.count))
      }
      location += line.utf16.count + 1
    }
    return ranges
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
}
