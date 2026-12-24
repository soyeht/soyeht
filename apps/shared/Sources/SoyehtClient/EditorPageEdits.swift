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
/// which would take that edit off the screen and put the next key in the wrong place. The code
/// pane (`EditorCaretKeeper`) and the writing panes (`WritingViewportText`) ask the same one.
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

// How a writing pane edits its text. Every surface, on each client, goes through these two: the
// text then knows which page it was edited over.
extension EngineClient {
  /// Replaces `range` of `text`, sends the edit and returns it with the offset just after the
  /// replacement. Nil, and nothing is sent, when it changes nothing (Backspace at the start),
  /// when `text` refuses it (`WritingViewportText.replace`), or while `text` still has an edit
  /// the engine refused.
  public func type(
    _ replacement: String, over range: NSRange, in text: inout WritingViewportText,
    of fileId: String
  ) -> (edit: TextEdit, cursor: Int)? {
    guard range.length > 0 || !replacement.isEmpty, mayType(in: text, over: range, of: fileId),
      let change = text.replace(range, with: replacement)
    else { return nil }
    send(change.edit, madeIn: &text, of: fileId)
    return change
  }

  /// Makes and sends an edit of a screenplay. False, and nothing is sent, while `text` still has
  /// an edit the engine refused.
  public func type(
    _ edit: ScreenplayTypingEdit, in text: inout WritingViewportText, of fileId: String
  ) -> Bool {
    guard mayType(in: text, over: edit.range, of: fileId) else { return false }
    text.source = edit.source
    send(edit.wireEdit, madeIn: &text, of: fileId)
    return true
  }

  /// False while `text` still has an edit the engine refused, until the page without it is drawn:
  /// a key would go to a place that is off by that edit. False too for an edit of all the text
  /// while the document has more, and until what an Undo or a Redo left is on screen.
  private func mayType(
    in text: WritingViewportText, over range: NSRange, of fileId: String
  ) -> Bool {
    guard !holdsKeyForHistory(text, of: fileId) else { return false }
    guard let view = editorFiles[fileId], view.textDiscards != text.discards else {
      return !refusesPart(range, of: text, in: fileId)
    }
    answerRefusedKey(fileId)
    return false
  }

  /// The page is noted first: without a connection the edit makes a newer one, which has it.
  private func send(
    _ edit: TextEdit, madeIn text: inout WritingViewportText, of fileId: String
  ) {
    text.edited(over: editorFiles[fileId]?.pageRead)
    enqueueEditorEdits(fileId: fileId, edits: [edit])
  }

  // Undo and Redo of a writing pane: the engine's history of the file (contract 09, item 9f).

  /// Undoes or redoes in the file of a writing pane, as `replayEditorHistory` does, and tells the
  /// person when it cannot. The caret then lands where the change was (`WritingViewportText.take`).
  /// `nothingToReplay` runs when the engine's history has no such step. Nil when nothing was
  /// asked: an Undo or a Redo is on its way, or there is no connection.
  @discardableResult
  public func replayWritingHistory(
    _ fileId: String, _ direction: EditorHistoryDirection,
    nothingToReplay: (@MainActor () -> Void)? = nil
  ) -> Task<Void, Never>? {
    guard writingHistoryHolds[fileId] != .asked, editorFiles[fileId] != nil else { return nil }
    // A request would wait for a connection, and change the text when nobody expects it.
    guard connected else {
      tell(ClientFailure.disconnected)
      return nil
    }
    writingHistoryHolds[fileId] = .asked
    return Task {
      if await replayHeldWritingHistory(fileId, direction) == false { nothingToReplay?() }
    }
  }

  /// Whether the engine changed the text; nil when it was not asked or did not say.
  private func replayHeldWritingHistory(
    _ fileId: String, _ direction: EditorHistoryDirection
  ) async -> Bool? {
    let discards = editorFiles[fileId]?.textDiscards
    sendAgainWhatWasUnanswered(fileId)
    await settleEditorWrites(fileId)
    // The engine refused what was typed while it was on its way, and the person was told. An
    // Undo now would take back the words before it, which are still on screen.
    guard editorFiles[fileId]?.textDiscards == discards else {
      writingHistoryHolds[fileId] = nil
      return nil
    }
    let before = editorFiles[fileId]?.file.revision
    var applied: Bool?
    do {
      applied = try await replayEditorHistory(fileId, direction: direction).applied
    } catch {
      tell(error)
    }
    let view = editorFiles[fileId]
    writingHistoryHolds[fileId] =
      view?.file.revision == before
      ? nil : view.flatMap { UInt64($0.file.revision) }.map(WritingHistoryHold.awaitsPage)
    // The request put off the reload that the last key was owed, or the new page did not come.
    if view?.viewport?.file.revision != view?.file.revision { scheduleEditorReload(fileId) }
    return applied
  }

  /// Whether a key of a writing pane that shows `text` is not taken: an Undo or a Redo is on its
  /// way, or what it left is not on screen yet.
  func holdsKeyForHistory(_ text: WritingViewportText, of fileId: String) -> Bool {
    guard let hold = writingHistoryHolds[fileId], let view = editorFiles[fileId] else {
      return false
    }
    if case .awaitsPage(let revision) = hold, text.revision >= revision {
      writingHistoryHolds[fileId] = nil
      return false
    }
    if !connected {
      tell(ClientFailure.disconnected)
    } else if hold != .asked, editorRefreshTasks[fileId] == nil,
      view.viewport?.file.revision != view.file.revision
    {
      scheduleEditorReload(fileId)
    }
    return true
  }
}
