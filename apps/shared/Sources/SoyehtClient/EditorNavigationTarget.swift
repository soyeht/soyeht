import Foundation
import SoyehtProtocol

/// Where the editor view is asked to land: a caret, or a selection, at lines of the whole file.
public struct EditorNavigationTarget: Sendable {
  public let id: String
  public let fileId: String
  public private(set) var position: TextPosition
  /// When set, the landing selects `position..<selectionEnd`, such as a match.
  public let selectionEnd: TextPosition?
  /// When set, the landing is a move to this end of the file.
  public let boundary: EditorDocumentBoundary?
  /// A caret that waits for its page (`EditorCaretKeeper`): it goes with its line.
  private(set) var followsLine = false

  public init(
    id: String, fileId: String, position: TextPosition, selectionEnd: TextPosition? = nil,
    boundary: EditorDocumentBoundary? = nil
  ) {
    self.id = id
    self.fileId = fileId
    self.position = position
    self.selectionEnd = selectionEnd
    self.boundary = boundary
  }

  /// What of the `landing` the view brings on screen: all of it, or, for a move to an end of
  /// the file, the side that moved.
  public func revealed(in landing: NSRange) -> NSRange {
    switch boundary {
    case .start: NSRange(location: landing.location, length: 0)
    case .end: NSRange(location: NSMaxRange(landing), length: 0)
    case nil: landing
    }
  }
}

extension EditorNavigationTarget {
  /// A caret at `place` of `file`; past the end it is on the last line.
  init(caret place: TextPosition, in file: FileDocument, followsLine: Bool = false) {
    let line = min(place.line, max(file.lineCount, 1) - 1)
    self.init(
      id: UUID().uuidString, fileId: file.fileId,
      position: TextPosition(line: line, column: place.column))
    self.followsLine = followsLine
  }

  /// The target once `move` gave the lines of `file` other numbers; nil when it stays as it is.
  func following(_ move: EditorLineMove, in file: FileDocument) -> Self? {
    guard followsLine, fileId == file.fileId else { return nil }
    var target = self
    target.position = move.moved(position)
    return target
  }

  /// The line, from zero, that a Go to Line entry names, or nil when it names none, so that
  /// nothing moves. A number past the end of the file is clamped to its last line by
  /// `goToEditorLine`, however large it is.
  public static func line(named entry: String) -> UInt32? {
    let digits = entry.trimmingCharacters(in: .whitespaces)
    guard !digits.isEmpty, digits.utf8.allSatisfy({ UInt8(ascii: "0")...UInt8(ascii: "9") ~= $0 })
    else { return nil }
    let number = UInt32(digits) ?? .max
    return number == 0 ? nil : number - 1
  }

  /// What Go to Line says of an entry that names no line.
  public static let noLineNamed = "Enter a line number in an open editor file"

  /// What the palette says under a Go to Line entry before Return: where it will go, or that it
  /// names no line. Nil for an empty entry. `lineCount` is the file's length, nil while it is
  /// not known.
  public static func preview(of entry: String, lineCount: UInt32?) -> String? {
    guard !entry.trimmingCharacters(in: .whitespaces).isEmpty else { return nil }
    guard let line = line(named: entry) else { return noLineNamed }
    if let lineCount, line >= max(lineCount, 1) {
      return "Go to the last line, \(max(lineCount, 1))"
    }
    return "Go to line \(line + 1)"
  }
}

/// Which row of the editor navigation palette is highlighted across its three drawn sections
/// (commands, then symbols, then matches), and how arrow steps and new results move it.
public struct EditorPaletteSelection: Equatable, Sendable {
  /// The highlighted row inside one of the palette's three sections.
  public enum Row: Equatable, Sendable {
    case command(Int)
    case symbol(Int)
    case match(Int)
  }

  private var commands = 0
  private var symbols = 0
  private var matches = 0
  /// The highlighted row in drawn order, or `nil` when there is none.
  public private(set) var index: Int?

  public init(commands: Int = 0, symbols: Int = 0, matches: Int = 0) {
    reset(commands: commands, symbols: symbols, matches: matches)
  }

  private var count: Int { commands + symbols + matches }

  /// The highlighted row, as its section counts it.
  public var row: Row? {
    guard let index else { return nil }
    if index < commands { return .command(index) }
    if index < commands + symbols { return .symbol(index - commands) }
    return .match(index - commands - symbols)
  }

  /// Moves the highlight by `step` rows, never past either end.
  public mutating func move(by step: Int) {
    index = FloatingMenuHighlight.moved(from: index, by: step, count: count)
  }

  /// Takes the sizes of a new result. What was searched for comes before the commands that share
  /// its words, so the highlight starts on the first symbol or match when there is one.
  public mutating func reset(commands: Int, symbols: Int, matches: Int) {
    self.commands = commands
    self.symbols = symbols
    self.matches = matches
    index = FloatingMenuHighlight.initial(
      chosen: symbols + matches > 0 ? commands : 0, count: count)
  }
}
