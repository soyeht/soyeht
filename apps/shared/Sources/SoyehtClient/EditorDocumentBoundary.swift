import Foundation
import SoyehtProtocol

/// The start or the end of a whole file, where Cmd+Up, Cmd+Down, their Shift forms and Vim's
/// `gg` and `G` go. The text view holds a part of the loaded page (`EditorDisplayWindow`), so
/// its own motion reaches these only while that part does.
public enum EditorDocumentBoundary: Equatable, Sendable {
  case start, end

  /// True when the text held already reaches this boundary of the file.
  public func isHeld(by held: FileReadResult) -> Bool {
    self == .start ? held.fromLine == 0 : held.toLine >= held.file.lineCount
  }

  /// Where the move lands once `page` holds the boundary: the caret there, or, with
  /// `selection`, what it grows to from the end that stays. A selection is held by one page, so
  /// an end that stays outside `page` starts where the page does.
  func target(in page: FileReadResult, extending selection: SoyehtProtocol.TextRange?)
    -> EditorNavigationTarget
  {
    let edge =
      self == .start
      ? TextPosition(line: 0, column: 0)
      : TextPosition(line: max(page.file.lineCount, 1) - 1, column: .max)
    var from = edge
    var to: TextPosition?
    switch (selection, self) {
    case (let selection?, .start):
      let anchor = selection.end
      to = anchor.line < page.toLine ? anchor : TextPosition(line: page.toLine - 1, column: .max)
    case (let selection?, .end):
      let anchor = selection.start
      from = anchor.line >= page.fromLine ? anchor : TextPosition(line: page.fromLine, column: 0)
      to = edge
    case (nil, _): break
    }
    return EditorNavigationTarget(
      id: UUID().uuidString, fileId: page.file.fileId, position: from, selectionEnd: to,
      boundary: self)
  }
}

extension EngineClient {
  /// Moves to a boundary of the file that the text `held` stops short of. False leaves the key
  /// to the text view, whose own motion reaches it.
  public func reachEditorBoundary(
    _ boundary: EditorDocumentBoundary, held: FileReadResult?,
    extending selection: SoyehtProtocol.TextRange?
  ) -> Bool {
    guard let held, !boundary.isHeld(by: held) else { return false }
    Task {
      do {
        try await goToEditorBoundary(held.file.fileId, boundary, extending: selection)
      } catch {
        problem = error.localizedDescription
      }
    }
    return true
  }

  /// Goes to the boundary as to any line of the file, reading the page that holds it when the
  /// loaded one does not. Only that page is read, however long the file is.
  func goToEditorBoundary(
    _ fileId: String, _ boundary: EditorDocumentBoundary,
    extending selection: SoyehtProtocol.TextRange?
  ) async throws {
    await settleEditorWrites(fileId)
    guard let file = editorFiles[fileId]?.file else { throw ClientFailure.invalidSnapshot }
    let line = boundary == .start ? 0 : max(file.lineCount, 1) - 1
    // A selection that fits the last page reads that page, so that both its ends are on it.
    let lastPage =
      max(file.lineCount, EditorViewportPaging.pageLines) - EditorViewportPaging.pageLines
    let fitting = selection.map { boundary == .end && $0.start.line >= lastPage } ?? false
    try await showEditorTarget(
      EditorNavigationTarget(
        id: UUID().uuidString, fileId: fileId,
        position: TextPosition(line: line, column: boundary == .start ? 0 : .max),
        boundary: boundary),
      reading: fitting ? lastPage : nil)
    // The selection is named once the page says how much of it that page holds.
    guard selection != nil, let page = editorFiles[fileId]?.viewport else { return }
    editorNavigationTarget = boundary.target(in: page, extending: selection)
  }
}
