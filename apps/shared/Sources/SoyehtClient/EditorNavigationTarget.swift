import Foundation
import SoyehtProtocol

/// Where the editor view is asked to land: a caret, or a selection, at lines of the whole file.
public struct EditorNavigationTarget: Sendable {
  public let id: String
  public let fileId: String
  public let position: TextPosition
  /// When set, the landing selects `position..<selectionEnd`, such as a match.
  public let selectionEnd: TextPosition?
  /// When set, the landing is a move to this end of the file.
  public let boundary: EditorDocumentBoundary?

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
}
