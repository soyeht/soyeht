import Foundation
import SoyehtProtocol

struct ScreenplayAdvanceEdit: Equatable, Sendable {
  let range: NSRange
  let replacement: String
}

public struct ScreenplayTypingEdit: Sendable {
  /// The text after the edit, and the range of the text before it that `wireEdit` replaces.
  public let source: String
  public let range: NSRange
  public let cursor: Int
  public let activeLine: UInt32
  public let wireEdit: TextEdit
}

/// Every edit of a screenplay's text, on each client: what is typed, what Return and Tab make and
/// what the element menu writes. The text view's own `isEditable` stops only the first, so all
/// three are nil while the file takes no edits, or while the text does not hold the caret.
extension EditorFileView {
  public func screenplayTyping(
    in text: WritingViewportText, range: NSRange, replacement: String
  ) -> ScreenplayTypingEdit? {
    guard takesEdits, text.away == nil else { return nil }
    return ScreenplayInteraction.typingEdit(
      source: text.source, firstLine: text.firstLine, range: range, replacement: replacement)
  }

  /// Return, or Tab, at `cursor` in an element of `kind`.
  public func screenplayAdvance(
    in text: WritingViewportText, cursor: Int, kind: ScreenplayElementKind, tab: Bool
  ) -> ScreenplayTypingEdit? {
    ScreenplayInteraction.advanceEdit(source: text.source, cursor: cursor, kind: kind, tab: tab)
      .flatMap { screenplayTyping(in: text, range: $0.range, replacement: $0.replacement) }
  }

  /// The line of `range` written as an element of `kind`: with `words`, or with its own.
  public func screenplayLine(
    in text: WritingViewportText, range: NSRange, words: String?, as kind: ScreenplayElementKind
  ) -> ScreenplayTypingEdit? {
    let source = text.source as NSString
    guard NSMaxRange(range) <= source.length else { return nil }
    let line = ScreenplayInteraction.formattedLine(words ?? source.substring(with: range), as: kind)
    return screenplayTyping(in: text, range: range, replacement: line)
  }
}

public struct ScreenplayLineProjection: Equatable, Sendable {
  public let hiddenRanges: [NSRange]
  public let openingTransition: Bool

  public init(hiddenRanges: [NSRange], openingTransition: Bool) {
    self.hiddenRanges = hiddenRanges
    self.openingTransition = openingTransition
  }
}

public enum ScreenplayInteraction {
  static func typingEdit(
    source: String, firstLine: UInt32, range: NSRange, replacement: String
  ) -> ScreenplayTypingEdit? {
    let raw = source as NSString
    guard NSMaxRange(range) <= raw.length,
      let start = EditorEditing.textPosition(
        text: source, viewportStartLine: firstLine, utf16Offset: range.location),
      let end = EditorEditing.textPosition(
        text: source, viewportStartLine: firstLine, utf16Offset: NSMaxRange(range))
    else { return nil }
    let updated = raw.replacingCharacters(in: range, with: replacement)
    let cursor = range.location + replacement.utf16.count
    let line =
      EditorEditing.textPosition(
        text: updated, viewportStartLine: firstLine, utf16Offset: cursor)?.line ?? start.line
    return ScreenplayTypingEdit(
      source: updated, range: range, cursor: cursor, activeLine: line,
      wireEdit: TextEdit(range: .init(start: start, end: end), text: replacement))
  }

  public static func element(
    at line: UInt32, in structure: WritingStructureResult
  ) -> ScreenplayElement? {
    structure.elements.first { line >= $0.startLine && line <= $0.endLine }
  }

  public static func variants(
    at line: UInt32, in structure: WritingStructureResult
  ) -> WritingLineVariants? {
    structure.variants.first { $0.line == line }
  }

  public static func nextKind(
    after kind: ScreenplayElementKind, tab: Bool
  ) -> ScreenplayElementKind {
    switch (kind, tab) {
    case (.scene_heading, _): .action
    case (.character, _), (.parenthetical, _): .dialogue
    case (.dialogue, true): .parenthetical
    case (.dialogue, false): .character
    case (.action, true): .character
    case (.transition, _), (.shot, _): .scene_heading
    default: .action
    }
  }

  static func formattedLine(
    _ source: String, as kind: ScreenplayElementKind
  ) -> String {
    let text = source.trimmingCharacters(in: .whitespacesAndNewlines)
    switch kind {
    case .scene_heading:
      return text.isEmpty ? ".INT. " : "." + unforced(text).uppercased()
    case .character:
      return text.isEmpty ? "@" : "@" + unforced(text).uppercased()
    case .parenthetical:
      return "(" + text.trimmingCharacters(in: CharacterSet(charactersIn: "()")) + ")"
    case .transition:
      return ">" + unforced(text).uppercased()
    case .shot:
      let upper = unforced(text).uppercased()
      return upper.hasSuffix(":") ? upper : upper + ":"
    case .action, .dialogue:
      return unforced(text)
    }
  }

  static func advanceEdit(
    source: String, cursor: Int, kind: ScreenplayElementKind, tab: Bool
  ) -> ScreenplayAdvanceEdit? {
    let raw = source as NSString
    guard cursor >= 0, cursor <= raw.length else { return nil }
    let lineRange = raw.lineRange(for: NSRange(location: cursor, length: 0))
    let contentRange = lineContentRange(lineRange, in: raw)
    let content = raw.substring(with: contentRange)
    let next = nextKind(after: kind, tab: tab)
    let seed = formattedLine("", as: next)
    if tab && content.trimmingCharacters(in: .whitespaces).isEmpty {
      return ScreenplayAdvanceEdit(range: contentRange, replacement: seed)
    }
    return ScreenplayAdvanceEdit(range: contentRange, replacement: content + "\n\n" + seed)
  }

  public static func suggestions(
    for kind: ScreenplayElementKind, prefix: String, in structure: WritingStructureResult
  ) -> [String] {
    let candidates = candidates(for: kind, structure: structure)
    let needle = unforced(prefix).uppercased()
    return candidates.filter { needle.isEmpty || $0.uppercased().hasPrefix(needle) }
  }

  /// Resolves the SmartType vocabulary for the active line. A parsed line keeps its own kind;
  /// an empty line advances from the preceding element instead of silently becoming Action.
  public static func suggestionKind(
    at line: UInt32, in structure: WritingStructureResult
  ) -> ScreenplayElementKind {
    if let element = element(at: line, in: structure) { return element.kind }
    guard
      let previous = structure.elements
        .filter({ $0.endLine < line })
        .max(by: { $0.endLine < $1.endLine })
    else { return .scene_heading }
    return nextKind(after: previous.kind, tab: false)
  }

  /// A one-shot UI edit belongs only to the exact file viewport that issued it. A reload
  /// advances the revision, so a request retained across a viewport remount is rejected.
  public static func editRequestMatchesViewport(
    requestFileId: String, requestRevision: String,
    viewportFileId: String, viewportRevision: String
  ) -> Bool {
    requestFileId == viewportFileId && requestRevision == viewportRevision
  }

  public static func adjacentVariant(
    in variants: WritingLineVariants, delta: Int
  ) -> WritingVariant? {
    guard !variants.alternates.isEmpty else { return nil }
    let count = variants.alternates.count
    let selected = min(Int(variants.selectedIndex), count - 1)
    let next = (selected + delta % count + count) % count
    return variants.alternates[next]
  }

  public static func lineProjection(
    source: String, kind: ScreenplayElementKind
  ) -> ScreenplayLineProjection {
    let raw = source as NSString
    var hidden: [NSRange] = []
    if kind == .action, source.lowercased().hasPrefix("[action]") {
      let markerLength = min(raw.length, 8 + source.dropFirst(8).prefix(while: { $0 == " " }).count)
      hidden.append(NSRange(location: 0, length: markerLength))
    }
    if [.scene_heading, .character, .transition].contains(kind), let first = source.first,
      ".@>".contains(first)
    {
      hidden.append(NSRange(location: 0, length: 1))
    }
    if kind == .transition, source.hasSuffix(">"), raw.length > 0 {
      hidden.append(NSRange(location: raw.length - 1, length: 1))
    }
    if kind == .character, source.hasSuffix(":"), raw.length > 0 {
      hidden.append(NSRange(location: raw.length - 1, length: 1))
    }
    let visible = visibleText(source, hiddenRanges: hidden).uppercased()
    return ScreenplayLineProjection(
      hiddenRanges: hidden, openingTransition: kind == .transition && visible == "FADE IN:")
  }

  private static func candidates(
    for kind: ScreenplayElementKind, structure: WritingStructureResult
  ) -> [String] {
    switch kind {
    case .transition:
      return ["CUT TO:", "DISSOLVE TO:", "FADE IN:", "FADE OUT:"]
    case .character:
      return unique(
        structure.elements.filter { $0.kind == .character }.map { characterName($0.text) })
    case .parenthetical:
      return ["(V.O.)", "(O.S.)", "(CONT'D)"]
    case .scene_heading:
      return unique(structure.scenes.map { sceneLocation($0.heading) })
    default:
      return []
    }
  }

  private static func visibleText(_ source: String, hiddenRanges: [NSRange]) -> String {
    let mutable = NSMutableString(string: source)
    for range in hiddenRanges.sorted(by: { $0.location > $1.location }) {
      guard NSMaxRange(range) <= mutable.length else { continue }
      mutable.deleteCharacters(in: range)
    }
    return String(mutable).trimmingCharacters(in: .whitespacesAndNewlines)
  }

  private static func lineContentRange(_ lineRange: NSRange, in source: NSString) -> NSRange {
    var length = lineRange.length
    while length > 0 {
      let scalar = source.character(at: lineRange.location + length - 1)
      guard scalar == 10 || scalar == 13 else { break }
      length -= 1
    }
    return NSRange(location: lineRange.location, length: length)
  }

  private static func unique(_ values: [String]) -> [String] {
    var seen = Set<String>()
    return values.filter { !$0.isEmpty && seen.insert($0).inserted }
  }

  private static func unforced(_ value: String) -> String {
    value.trimmingCharacters(in: CharacterSet(charactersIn: ".@><"))
      .trimmingCharacters(in: .whitespaces)
  }

  private static func characterName(_ value: String) -> String {
    value.components(separatedBy: " (").first?.trimmingCharacters(in: .whitespaces) ?? value
  }

  private static func sceneLocation(_ value: String) -> String {
    let withoutPrefix = value.split(separator: ".", maxSplits: 1).last.map(String.init) ?? value
    return withoutPrefix.components(separatedBy: " - ").first?
      .trimmingCharacters(in: .whitespaces) ?? withoutPrefix
  }
}
