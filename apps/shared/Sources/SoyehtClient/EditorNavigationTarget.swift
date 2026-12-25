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

extension EngineClient {
  // A command that names a line counts it in the whole file: the loaded page is only what is
  // drawn.

  /// Puts the caret on `line` of the file and shows it. A line past the end is the last one.
  public func goToEditorLine(_ fileId: String, line: UInt32, column: UInt32 = 0) async throws {
    await settleEditorWrites(fileId)
    guard let file = editorFiles[fileId]?.file else { throw ClientFailure.invalidSnapshot }
    try await showEditorTarget(
      EditorNavigationTarget(caret: TextPosition(line: line, column: column), in: file))
  }

  /// Names the target before its page is read, so the view gets both together: a page without
  /// its target is scrolled where the last one was, and the view asks for the page of that
  /// place instead. `start` is the page to read for it when the caller knows a better one.
  /// `other` is a second line the page has to hold, for a move with two ends.
  func showEditorTarget(
    _ target: EditorNavigationTarget, reading start: UInt32? = nil, and other: UInt32? = nil
  ) async throws {
    editorNavigationTarget = target
    var line = target.position.line
    func moved() -> UInt32? {
      editorNavigationTarget.flatMap { $0.id == target.id ? $0.position.line : nil }
    }
    do {
      try await loadEditorPage(target.fileId, holding: line, and: other, from: start)
      // The target went with its line while the page was read, maybe off that page.
      while let now = moved(), now != line {
        line = now
        try await loadEditorPage(target.fileId, holding: line, and: other, from: nil)
      }
    } catch {
      // Left pending, it would move the caret when its line came into view later.
      if editorNavigationTarget?.id == target.id { editorNavigationTarget = nil }
      throw error
    }
    // A later page request won: a target left behind would move the caret whenever its line
    // came into view.
    if moved() != nil, let view = editorFiles[target.fileId], let page = view.viewport {
      line = min(line, max(view.file.lineCount, 1) - 1)
      if line < page.fromLine || line >= page.toLine { editorNavigationTarget = nil }
    }
  }
}
