import Foundation
import SoyehtProtocol

/// What a text view does with the page the client holds.
public enum EditorPageDrawing: Sendable {
  /// The page was read before the last key: the text stays, and the reload that key is owed
  /// brings the next page.
  case keepsText
  /// Such a page, whose text is the one that was typed in: what surrounds the text follows it.
  case follows
  case draws
}

/// Tells a page that has every edit of the text on screen from one read before the last of them,
/// which would take that edit off the screen and put the next key in the wrong place
/// (`EditorCaretKeeper`).
struct EditorPageEdits: Sendable {
  /// The newest page the client held when the text on screen was last edited.
  private var editedOver: UInt64?

  /// The text on screen is about to be edited over `page` (`EditorFileView.pageRead`), the one
  /// the client holds now.
  mutating func edited(over page: UInt64?) { editedOver = page }

  /// Whether `page` is drawn. `isOnScreen` says that the text on screen was rendered from it. A
  /// page with every edit in it, read or typed in without a connection, is newer than the last
  /// edit and is drawn.
  mutating func drawing(of page: UInt64, isOnScreen: Bool) -> EditorPageDrawing {
    guard let edited = editedOver, page <= edited else {
      editedOver = nil
      return .draws
    }
    return isOnScreen ? .follows : .keepsText
  }
}

// How a writing pane edits its text. Every surface, on each client, goes through these: a key
// whose place is the caret waits while that is not on screen (`keeps`), and `caret` then knows
// which page the text was edited over (`type`).
extension EngineClient {
  /// Keeps `key` when its place is the caret, and the page on screen does not hold the caret. It
  /// is done once that page is. A writing pane has no status bar: without a connection, when no
  /// page can come, the person is told at each key that it was not taken.
  public func keeps(_ key: @escaping EditorCaretKeeper.Key, for caret: EditorCaretKeeper) -> Bool {
    guard caret.holds(key) else { return false }
    if caret.away != nil, !connected {
      tell(ClientFailure.editorCommand(ClientPolicy.editorNotConnectedCaretAway))
    }
    return true
  }

  /// Replaces `range` of `text`, sends the edit and returns it with the offset just after the
  /// replacement. Nil, and nothing is sent, when it changes nothing (Backspace at the start),
  /// when `text` refuses it (`WritingViewportText.replace`), or while `text` still has an edit
  /// the engine refused.
  public func type(
    _ replacement: String, over range: NSRange, in text: inout WritingViewportText,
    caret: EditorCaretKeeper, of fileId: String
  ) -> (edit: TextEdit, cursor: Int)? {
    guard range.length > 0 || !replacement.isEmpty,
      mayType(in: text, over: range, caret: caret, of: fileId),
      let change = text.replace(range, with: replacement)
    else { return nil }
    send(change.edit, caret: caret, of: fileId)
    caret.placed(on: text.line(utf16Offset: change.cursor))
    return change
  }

  /// Makes and sends an edit of a screenplay. False, and nothing is sent, while `text` still has
  /// an edit the engine refused.
  public func type(
    _ edit: ScreenplayTypingEdit, in text: inout WritingViewportText, caret: EditorCaretKeeper,
    of fileId: String
  ) -> Bool {
    guard mayType(in: text, over: edit.range, caret: caret, of: fileId) else { return false }
    text.source = edit.source
    send(edit.wireEdit, caret: caret, of: fileId)
    caret.placed(on: edit.activeLine)
    return true
  }

  /// False while `text` still has an edit the engine refused, until the page without it is drawn:
  /// a key would go to a place that is off by that edit. False too for an edit of all the text
  /// while the document has more, and at the start of the text while the caret is not on screen:
  /// the text view only draws its own there, and what goes elsewhere (a drop) has its place.
  private func mayType(
    in text: WritingViewportText, over range: NSRange, caret: EditorCaretKeeper,
    of fileId: String
  ) -> Bool {
    guard caret.away == nil || range != NSRange(location: 0, length: 0) else { return false }
    guard let view = editorFiles[fileId], view.textDiscards != text.discards else {
      return !refusesPart(range, of: text, in: fileId)
    }
    answerRefusedKey(fileId)
    return false
  }

  /// The page is noted first: without a connection the edit makes a newer one, which has it.
  private func send(_ edit: TextEdit, caret: EditorCaretKeeper, of fileId: String) {
    caret.edited()
    enqueueEditorEdits(fileId: fileId, edits: [edit])
  }
}
