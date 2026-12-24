import Foundation
import SoyehtProtocol

// A writing pane shows one page of its document. A command that names the start, the end or all
// of the text means the document, not the page.

/// A command of a text view that goes to one end of the document.
public struct WritingEndCommand: Equatable, Sendable {
  public enum End: Sendable { case start, end }
  public let end: End
  /// Whether it takes the text on the way there into the selection.
  public let extendsSelection: Bool

  public init(_ end: End, extendsSelection: Bool) {
    (self.end, self.extendsSelection) = (end, extendsSelection)
  }

  /// The command as AppKit names it; nil when it is another one.
  public init?(selector: String) {
    switch selector {
    case "moveToBeginningOfDocument:": self.init(.start, extendsSelection: false)
    case "moveToEndOfDocument:": self.init(.end, extendsSelection: false)
    case "moveToBeginningOfDocumentAndModifySelection:": self.init(.start, extendsSelection: true)
    case "moveToEndOfDocumentAndModifySelection:": self.init(.end, extendsSelection: true)
    default: return nil
    }
  }
}

extension FileReadResult {
  /// Whether the document has lines this page does not.
  var isPart: Bool { !reaches(.start) || !reaches(.end) }

  func reaches(_ end: WritingEndCommand.End) -> Bool {
    end == .start ? fromLine == 0 : toLine >= file.lineCount
  }
}
