import Foundation

public enum WritingMarkdownLineKind: Equatable, Sendable {
  case blank
  case heading(level: Int)
  case paragraph
  case listItem(depth: Int, ordered: Bool)
  case quote
  case codeFence
  case code
  case table
  case image
}

public enum WritingMarkdownSpanKind: Equatable, Sendable {
  case strong
  case emphasis
  case inlineCode
  case link
  case syntax
}

public struct WritingMarkdownSpan: Equatable, Sendable {
  public let location: Int
  public let length: Int
  public let kind: WritingMarkdownSpanKind

  public init(location: Int, length: Int, kind: WritingMarkdownSpanKind) {
    self.location = location
    self.length = length
    self.kind = kind
  }
}

public struct WritingMarkdownLine: Equatable, Sendable {
  public let line: UInt32
  public let range: NSRange
  public let kind: WritingMarkdownLineKind
  public let rawSyntax: Bool

  public init(line: UInt32, range: NSRange, kind: WritingMarkdownLineKind, rawSyntax: Bool) {
    self.line = line
    self.range = range
    self.kind = kind
    self.rawSyntax = rawSyntax
  }
}

public struct WritingMarkdownProjection: Equatable, Sendable {
  public let text: String
  public let lines: [WritingMarkdownLine]
  public let spans: [WritingMarkdownSpan]

  public init(text: String, lines: [WritingMarkdownLine], spans: [WritingMarkdownSpan]) {
    self.text = text
    self.lines = lines
    self.spans = spans
  }

  static func render(
    source: String, firstLine: UInt32 = 0, activeLine: UInt32
  ) -> WritingMarkdownProjection {
    var page = WritingMarkdownPage()
    return page.update(source: source, firstLine: firstLine, activeLine: activeLine).projection
  }
}

/// The lines of a page of Markdown, kept from one key to the next: only those that are not drawn
/// as before are read and projected again.
struct WritingMarkdownPage {
  /// What an update changed: the lines from the first to the last that are drawn otherwise. Their
  /// projection counts from its own start, and takes the place of `range` in the text before.
  struct Change {
    let range: NSRange
    let projection: WritingMarkdownProjection
  }

  private struct Line {
    let source: String
    let shape: WritingMarkdownLineShape
    /// With the line break after it.
    var length = 0
    var hasBreak = false
    var kind = WritingMarkdownLineKind.blank
    var raw = false

    /// Whether `other` is the same source sign for sign: for `==` an accent of its own is the same
    /// as the letter that has it.
    func holds(_ other: String) -> Bool { source.utf8.elementsEqual(other.utf8) }

    /// Whether a line with the same source is drawn like this one.
    func isDrawn(like other: Line) -> Bool {
      kind == other.kind && raw == other.raw && hasBreak == other.hasBreak
    }
  }

  private var lines: [Line] = []

  mutating func update(source: String, firstLine: UInt32, activeLine: UInt32) -> Change {
    let old = lines
    let sources = source.components(separatedBy: "\n")
    let shorter = min(old.count, sources.count)
    var head = 0
    while head < shorter, old[head].holds(sources[head]) { head += 1 }
    var tail = 0
    while tail < shorter - head,
      old[old.count - tail - 1].holds(sources[sources.count - tail - 1])
    { tail += 1 }
    lines.replaceSubrange(
      head..<(old.count - tail),
      with: sources[head..<(sources.count - tail)].map {
        Line(source: $0, shape: WritingMarkdownProjection.shape(of: $0), length: $0.utf16.count + 1)
      })
    classify(firstLine: firstLine, activeLine: activeLine)

    var (first, last) = (0, 0)
    while first < head, lines[first].isDrawn(like: old[first]) { first += 1 }
    // Where no line has another source, `head` has them all, those at the end too.
    let end = head == old.count && head == lines.count ? head - first : tail
    while last < end,
      lines[lines.count - last - 1].isDrawn(like: old[old.count - last - 1])
    { last += 1 }
    let before = Self.length(old[..<first])
    return Change(
      range: NSRange(location: before, length: Self.length(old[first..<(old.count - last)])),
      projection: projection(of: first..<(lines.count - last), firstLine: firstLine))
  }

  /// What a line is depends on the lines around it: a block of code, and the rows of a table.
  private mutating func classify(firstLine: UInt32, activeLine: UInt32) {
    let tables = WritingMarkdownProjection.tableLineIndexes(lines.map(\.shape))
    var inFence = false
    for index in lines.indices {
      let own = lines[index].shape.own
      if own == .codeFence { inFence.toggle() }
      lines[index].kind =
        inFence && own != .codeFence
        ? .code : own ?? (tables.contains(index) ? .table : .paragraph)
      lines[index].raw = firstLine &+ UInt32(clamping: index) == activeLine
      lines[index].hasBreak = index + 1 < lines.count
    }
  }

  private func projection(of range: Range<Int>, firstLine: UInt32) -> WritingMarkdownProjection {
    let display = NSMutableString()
    for line in lines[range] { display.append(line.hasBreak ? line.source + "\n" : line.source) }
    var projected: [WritingMarkdownLine] = []
    var spans: [WritingMarkdownSpan] = []
    var offset = 0
    for index in range {
      let line = lines[index]
      projected.append(
        WritingMarkdownLine(
          line: firstLine &+ UInt32(clamping: index),
          range: NSRange(location: offset, length: line.length - 1), kind: line.kind,
          rawSyntax: line.raw))
      WritingMarkdownProjection.projectLine(
        line.source, kind: line.kind, globalOffset: offset, raw: line.raw, display: display,
        spans: &spans)
      offset += line.length
    }
    return WritingMarkdownProjection(text: display as String, lines: projected, spans: spans)
  }

  private static func length(_ lines: ArraySlice<Line>) -> Int {
    lines.reduce(0) { $0 + $1.length } - (lines.last?.hasBreak == false ? 1 : 0)
  }
}

/// What a line is by itself.
private struct WritingMarkdownLineShape {
  /// Nil for a paragraph, which can be a row of a table.
  let own: WritingMarkdownLineKind?
  let hasBar: Bool
  let separatesTable: Bool
}

extension WritingMarkdownProjection {
  fileprivate static let strong = try? NSRegularExpression(
    pattern: #"\*\*([^*\n]+)\*\*|__([^_\n]+)__"#)
  fileprivate static let emphasis = try? NSRegularExpression(
    pattern: #"(?<!\*)\*([^*\n]+)\*(?!\*)|(?<!_)_([^_\n]+)_(?!_)"#)
  fileprivate static let code = try? NSRegularExpression(pattern: #"`([^`\n]+)`"#)
  fileprivate static let link = try? NSRegularExpression(
    pattern: #"(!?)\[([^\]\n]+)\]\(([^)\n]+)\)"#)

  fileprivate static func shape(of line: String) -> WritingMarkdownLineShape {
    let hasBar = line.contains("|")
    return WritingMarkdownLineShape(
      own: ownKind(of: line), hasBar: hasBar, separatesTable: hasBar && isTableSeparator(line))
  }

  private static func ownKind(of line: String) -> WritingMarkdownLineKind? {
    let trimmed = line.trimmingCharacters(in: .whitespaces)
    if trimmed.hasPrefix("```") || trimmed.hasPrefix("~~~") { return .codeFence }
    if trimmed.isEmpty { return .blank }
    if let heading = headingPrefix(line) { return .heading(level: heading.level) }
    if trimmed.hasPrefix("![") { return .image }
    if quoteMarker(line) != nil { return .quote }
    return listMarker(line).map { .listItem(depth: $0.depth, ordered: $0.ordered) }
  }

  fileprivate static func projectLine(
    _ line: String, kind: WritingMarkdownLineKind, globalOffset: Int, raw: Bool,
    display: NSMutableString, spans: inout [WritingMarkdownSpan]
  ) {
    if raw { return }
    switch kind {
    case .heading:
      if let prefix = headingPrefix(line) { conceal(prefix.range, at: globalOffset, in: display) }
    case .quote:
      if let marker = quoteMarker(line) {
        replace(marker, at: globalOffset, with: "│", in: display)
      }
    case .listItem(_, let ordered):
      if let marker = listMarker(line) {
        if ordered {
          conceal(marker.marker, at: globalOffset, in: display)
          replace(
            NSRange(location: marker.marker.location, length: 1), at: globalOffset, with: "•",
            in: display)
        } else {
          replace(marker.marker, at: globalOffset, with: "•", in: display)
        }
      }
    case .codeFence:
      conceal(NSRange(location: 0, length: line.utf16.count), at: globalOffset, in: display)
      return
    case .code:
      return
    case .table:
      renderTableMarkers(line, at: globalOffset, in: display)
    case .blank, .paragraph, .image:
      break
    }
    inlineSpans(line, at: globalOffset, display: display, spans: &spans)
  }

  fileprivate static func inlineSpans(
    _ line: String, at offset: Int, display: NSMutableString,
    spans: inout [WritingMarkdownSpan]
  ) {
    let codeRanges = appendMatches(
      code, in: line, at: offset, kind: .inlineCode, display: display, spans: &spans)
    appendMatches(
      strong, in: line, at: offset, kind: .strong, excluding: codeRanges, display: display,
      spans: &spans)
    appendMatches(
      emphasis, in: line, at: offset, kind: .emphasis, excluding: codeRanges, display: display,
      spans: &spans)
    appendLinkMatches(
      line, at: offset, excluding: codeRanges, display: display, spans: &spans)
  }

  @discardableResult
  fileprivate static func appendMatches(
    _ expression: NSRegularExpression?, in line: String, at offset: Int,
    kind: WritingMarkdownSpanKind, excluding: [NSRange] = [], display: NSMutableString,
    spans: inout [WritingMarkdownSpan]
  ) -> [NSRange] {
    guard let expression else { return [] }
    let full = NSRange(location: 0, length: line.utf16.count)
    var matched: [NSRange] = []
    for match in expression.matches(in: line, range: full) {
      guard !overlaps(match.range, excluding) else { continue }
      let content = firstCapture(in: match)
      guard content.location != NSNotFound else { continue }
      matched.append(match.range)
      spans.append(
        WritingMarkdownSpan(location: offset + content.location, length: content.length, kind: kind)
      )
      concealOutside(content, within: match.range, at: offset, in: display)
    }
    return matched
  }

  fileprivate static func appendLinkMatches(
    _ line: String, at offset: Int, excluding: [NSRange] = [], display: NSMutableString,
    spans: inout [WritingMarkdownSpan]
  ) {
    guard let link else { return }
    let full = NSRange(location: 0, length: line.utf16.count)
    for match in link.matches(in: line, range: full) {
      guard !overlaps(match.range, excluding) else { continue }
      let label = match.range(at: 2)
      guard label.location != NSNotFound else { continue }
      spans.append(
        WritingMarkdownSpan(location: offset + label.location, length: label.length, kind: .link))
      concealOutside(label, within: match.range, at: offset, in: display)
    }
  }

  private static func overlaps(_ range: NSRange, _ excluded: [NSRange]) -> Bool {
    excluded.contains { NSIntersectionRange(range, $0).length > 0 }
  }

  fileprivate static func firstCapture(in match: NSTextCheckingResult) -> NSRange {
    for index in 1..<match.numberOfRanges {
      let range = match.range(at: index)
      if range.location != NSNotFound { return range }
    }
    return NSRange(location: NSNotFound, length: 0)
  }

  fileprivate static func concealOutside(
    _ content: NSRange, within whole: NSRange, at offset: Int, in display: NSMutableString
  ) {
    conceal(
      NSRange(location: whole.location, length: content.location - whole.location), at: offset,
      in: display)
    let trailing = NSMaxRange(whole) - NSMaxRange(content)
    conceal(NSRange(location: NSMaxRange(content), length: trailing), at: offset, in: display)
  }

  fileprivate static func conceal(_ range: NSRange, at offset: Int, in display: NSMutableString) {
    guard range.length > 0 else { return }
    display.replaceCharacters(
      in: NSRange(location: offset + range.location, length: range.length),
      with: String(repeating: "\u{200B}", count: range.length))
  }

  fileprivate static func replace(
    _ range: NSRange, at offset: Int, with value: String, in display: NSMutableString
  ) {
    guard range.length == value.utf16.count else { return }
    display.replaceCharacters(
      in: NSRange(location: offset + range.location, length: range.length), with: value)
  }

  fileprivate static func headingPrefix(_ line: String) -> (level: Int, range: NSRange)? {
    let values = Array(line.utf8)
    var index = 0
    while index < min(values.count, 3), values[index] == 32 { index += 1 }
    let start = index
    while index < values.count, values[index] == 35, index - start < 6 { index += 1 }
    guard index > start, index < values.count, values[index] == 32 else { return nil }
    let level = index - start
    while index < values.count, values[index] == 32 { index += 1 }
    return (level, NSRange(location: start, length: index - start))
  }

  fileprivate static func quoteMarker(_ line: String) -> NSRange? {
    let values = Array(line.utf8)
    var index = 0
    while index < values.count, values[index] == 32 { index += 1 }
    guard index < values.count, values[index] == 62 else { return nil }
    return NSRange(location: index, length: 1)
  }

  fileprivate static func listMarker(_ line: String) -> (
    marker: NSRange, depth: Int, ordered: Bool
  )? {
    let values = Array(line.utf8)
    var index = 0
    while index < values.count, values[index] == 32 { index += 1 }
    let depth = index / 2
    guard index < values.count else { return nil }
    if [42, 43, 45].contains(values[index]), index + 1 < values.count, values[index + 1] == 32 {
      return (NSRange(location: index, length: 1), depth, false)
    }
    let start = index
    while index < values.count, values[index] >= 48, values[index] <= 57 { index += 1 }
    guard index > start, index + 1 < values.count, values[index] == 46, values[index + 1] == 32
    else {
      return nil
    }
    return (NSRange(location: start, length: index - start + 1), depth, true)
  }

  fileprivate static func tableLineIndexes(_ lines: [WritingMarkdownLineShape]) -> Set<Int> {
    var result: Set<Int> = []
    for index in lines.indices where lines[index].separatesTable {
      guard index > 0, lines[index - 1].hasBar else { continue }
      result.insert(index - 1)
      result.insert(index)
      var body = index + 1
      while body < lines.count, lines[body].hasBar {
        result.insert(body)
        body += 1
      }
    }
    return result
  }

  fileprivate static func isTableSeparator(_ line: String) -> Bool {
    let cells = line.split(separator: "|", omittingEmptySubsequences: true)
    guard cells.count >= 2 else { return false }
    return cells.allSatisfy { cell in
      let value = cell.trimmingCharacters(in: .whitespaces).trimmingCharacters(
        in: CharacterSet(charactersIn: ":"))
      return value.count >= 3 && value.allSatisfy { $0 == "-" }
    }
  }

  fileprivate static func renderTableMarkers(
    _ line: String, at offset: Int, in display: NSMutableString
  ) {
    let separator = isTableSeparator(line)
    let pipeIndexes = line.utf16.enumerated().compactMap { index, value in
      value == 124 ? index : nil
    }
    for (index, value) in line.utf16.enumerated() {
      if value == 124 {
        if index == pipeIndexes.first || index == pipeIndexes.last {
          conceal(NSRange(location: index, length: 1), at: offset, in: display)
        } else {
          replace(NSRange(location: index, length: 1), at: offset, with: "\t", in: display)
        }
      } else if separator, value == 45 {
        replace(NSRange(location: index, length: 1), at: offset, with: "─", in: display)
      } else if separator, value == 58 {
        conceal(NSRange(location: index, length: 1), at: offset, in: display)
      }
    }
  }
}
