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
  /// The element kind newly made on `activeLine` by Return, Tab or the element menu.
  public let assumedKind: ScreenplayElementKind?
}

/// What happened to a screenplay's text or structure, for keeping `ScreenplayAssumedKinds` in step.
public enum ScreenplayAssumedChange: Sendable {
  case localEdit(TextEdit)
  case pageChanged
  case structure(revision: String, pageRevision: String, hasPendingEdits: Bool)
}

/// Element kinds of lines the person has just created (by Return, Tab or the element menu) before
/// the engine's next `WritingStructure` arrives.
public struct ScreenplayAssumedKinds: Equatable, Sendable {
  public private(set) var kinds: [UInt32: ScreenplayElementKind] = [:]

  public init() {}

  public var isEmpty: Bool { kinds.isEmpty }

  public mutating func assume(_ kind: ScreenplayElementKind, at line: UInt32) {
    kinds[line] = kind
  }

  /// Updates assumed kinds for a local edit (moving lines below it and dropping lines taken away),
  /// a page that changed the text in another way, or a structure from the engine (dropping them
  /// only when its revision is that of the page and nothing local is waiting).
  public mutating func apply(_ change: ScreenplayAssumedChange) {
    switch change {
    case .localEdit(let edit):
      guard !kinds.isEmpty else { return }
      let first = edit.range.start.line
      let last = edit.range.end.line
      guard last >= first else { return }
      let breaks = UInt32(edit.text.utf8.filter { $0 == 10 }.count)
      let headEmpty = edit.range.start.column == 0
      var next: [UInt32: ScreenplayElementKind] = [:]
      next.reserveCapacity(kinds.count)
      for (line, kind) in kinds {
        if line < first {
          next[line] = kind
        } else if line > last {
          let moved = Int64(line) + Int64(breaks) - Int64(last - first)
          if moved >= 0 { next[UInt32(moved)] = kind }
        }
      }
      if breaks == 0 {
        if let kept = headEmpty && edit.text.isEmpty ? kinds[last] : kinds[first] {
          next[first] = kept
        }
      } else if headEmpty {
        if edit.text.hasSuffix("\n"), let kept = kinds[last] {
          next[first + breaks] = kept
        }
      } else if let kept = kinds[first] {
        next[first] = kept
      }
      kinds = next
    case .pageChanged:
      kinds.removeAll()
    case .structure(let revision, let pageRevision, let hasPendingEdits):
      if !hasPendingEdits, revision == pageRevision {
        kinds.removeAll()
      }
    }
  }

  public mutating func apply(
    structure: WritingStructureResult, view: EditorFileView, hasPendingEdits: Bool
  ) {
    apply(
      .structure(
        revision: structure.document.file.revision,
        pageRevision: view.file.revision,
        hasPendingEdits: hasPendingEdits || view.textRevision != nil))
  }

  public func kind(at line: UInt32) -> ScreenplayElementKind? {
    kinds[line]
  }

  public func kind(
    at line: UInt32, in structure: WritingStructureResult
  ) -> ScreenplayElementKind? {
    kinds[line] ?? ScreenplayInteraction.element(at: line, in: structure)?.kind
  }
}

/// Every edit of a screenplay's text, on each client: what is typed, what Return and Tab make and
/// what the element menu writes. The text view's own `isEditable` stops only the first, so all
/// three are nil while the file takes no edits.
extension EditorFileView {
  public func screenplayTyping(
    in text: WritingViewportText, range: NSRange, replacement: String, cursorBack: Int = 0,
    assumedKind: ScreenplayElementKind? = nil
  ) -> ScreenplayTypingEdit? {
    guard takesEdits else { return nil }
    return ScreenplayInteraction.typingEdit(
      source: text.source, firstLine: text.firstLine, range: range, replacement: replacement,
      cursorBack: cursorBack, assumedKind: assumedKind)
  }

  /// Return over `selection` in an element of `kind`: advances at the end of the line, else
  /// splits the line or replaces the selection.
  public func screenplayReturn(
    in text: WritingViewportText, selection: NSRange, kind: ScreenplayElementKind
  ) -> ScreenplayTypingEdit? {
    if ScreenplayInteraction.returnAdvances(in: text, selection: selection) {
      return screenplayAdvance(in: text, cursor: selection.location, kind: kind, tab: false)
    }
    return screenplayTyping(in: text, range: selection, replacement: "\n")
  }

  /// Return, or Tab, at `cursor` in an element of `kind`.
  public func screenplayAdvance(
    in text: WritingViewportText, cursor: Int, kind: ScreenplayElementKind, tab: Bool
  ) -> ScreenplayTypingEdit? {
    let next = ScreenplayInteraction.nextKind(after: kind, tab: tab)
    let back = ScreenplayInteraction.seedCursorBack(for: next, empty: true)
    return ScreenplayInteraction.advanceEdit(
      source: text.source, cursor: cursor, kind: kind, tab: tab
    ).flatMap {
      screenplayTyping(
        in: text, range: $0.range, replacement: $0.replacement, cursorBack: back, assumedKind: next)
    }
  }

  /// The line of `range` written as an element of `kind`: with `words`, or with its own.
  public func screenplayLine(
    in text: WritingViewportText, range: NSRange, words: String?, as kind: ScreenplayElementKind
  ) -> ScreenplayTypingEdit? {
    let source = text.source as NSString
    guard NSMaxRange(range) <= source.length else { return nil }
    let raw = words ?? source.substring(with: range)
    let empty = raw.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
    let line = ScreenplayInteraction.formattedLine(raw, as: kind)
    let back = ScreenplayInteraction.seedCursorBack(for: kind, empty: empty)
    return screenplayTyping(
      in: text, range: range, replacement: line, cursorBack: back, assumedKind: kind)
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
    source: String, firstLine: UInt32, range: NSRange, replacement: String,
    cursorBack: Int = 0, assumedKind: ScreenplayElementKind? = nil
  ) -> ScreenplayTypingEdit? {
    let raw = source as NSString
    guard NSMaxRange(range) <= raw.length,
      let start = EditorEditing.textPosition(
        text: source, viewportStartLine: firstLine, utf16Offset: range.location),
      let end = EditorEditing.textPosition(
        text: source, viewportStartLine: firstLine, utf16Offset: NSMaxRange(range))
    else { return nil }
    let updated = raw.replacingCharacters(in: range, with: replacement)
    let cursor = range.location + max(0, replacement.utf16.count - cursorBack)
    let line =
      EditorEditing.textPosition(
        text: updated, viewportStartLine: firstLine, utf16Offset: cursor)?.line ?? start.line
    return ScreenplayTypingEdit(
      source: updated, range: range, cursor: cursor, activeLine: line,
      wireEdit: TextEdit(range: .init(start: start, end: end), text: replacement),
      assumedKind: assumedKind)
  }

  /// Whether Return goes on to the next element: only with nothing selected, at the end of a line.
  static func returnAdvances(in text: WritingViewportText, selection: NSRange) -> Bool {
    selection.length == 0
      && selection.location == NSMaxRange(text.contentRange(atLocation: selection.location))
  }

  /// Empty parentheticals (`()`) and shots (`:`) end with their closing punctuation, so the caret
  /// starts one UTF-16 unit before the end.
  static func seedCursorBack(for kind: ScreenplayElementKind, empty: Bool) -> Int {
    empty && (kind == .parenthetical || kind == .shot) ? 1 : 0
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

  /// A one-shot UI edit belongs only to the page of the file that issued it. The person's own
  /// edits change the revision and leave the page; another writer's edit, or a page read again
  /// (also across a viewport remount), refuses it.
  public static func editRequestMatchesViewport(
    requestFileId: String, requestRevision: String,
    requestPageRead: UInt64, in view: EditorFileView
  ) -> Bool {
    guard requestFileId == view.file.fileId, view.textRevision == nil else { return false }
    return requestRevision == view.file.revision || requestPageRead == view.pageRead
  }

  public static func variantRequestProblem(_ result: WritingVariantRequestResult) -> String? {
    result.delivered ? nil : "The agent pane is no longer available to request another take."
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
