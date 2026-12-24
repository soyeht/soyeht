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

  fileprivate func reaches(_ end: WritingEndCommand.End) -> Bool {
    end == .start ? fromLine == 0 : toLine >= file.lineCount
  }
}

extension EngineClient {
  /// Does `command` when the page on screen does not reach that end of the document, and says
  /// whether it did: the page of that end is read and the caret lands there
  /// (`WritingViewportText.take`). A selection cannot go past the page, so the person is told.
  /// False when the text view does the command itself.
  public func does(_ command: WritingEndCommand, in fileId: String) -> Bool {
    guard let page = editorFiles[fileId]?.viewport, !page.reaches(command.end) else {
      return false
    }
    if command.extendsSelection {
      tell(ClientFailure.editorCommand(WritingDisplayText.selectionPastPart(page)))
    } else {
      let line = command.end == .start ? 0 : page.file.lineCount
      let column = command.end == .start ? 0 : UInt32.max
      perform { try await self.goToEditorLine(fileId, line: line, column: column) }
    }
    return true
  }

  /// Whether an edit of `range` would take the text of the page for the text of the document, as
  /// after Select All, and leave the lines that are not loaded. The person is told.
  func refusesPart(_ range: NSRange, of text: WritingViewportText, in fileId: String) -> Bool {
    guard let page = part(covering: range, of: text, in: fileId) else { return false }
    tell(ClientFailure.editorCommand(WritingDisplayText.editOfPart(page)))
    return true
  }

  /// The person copied `range`. Says which lines that was when it is all of the page and the
  /// document has more, as after Select All.
  public func didCopy(_ range: NSRange, of text: WritingViewportText, in fileId: String) {
    guard let page = part(covering: range, of: text, in: fileId) else { return }
    tell(ClientFailure.editorCommand(WritingDisplayText.copyOfPart(page)))
  }

  /// The page on screen, when `range` is all its text and the document has more.
  private func part(
    covering range: NSRange, of text: WritingViewportText, in fileId: String
  ) -> FileReadResult? {
    guard range.length > 0, range.length == text.source.utf16.count,
      let page = editorFiles[fileId]?.viewport, page.isPart
    else { return nil }
    return page
  }
}
