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

  /// Takes a move past the text `held` when that text stops short of this boundary, and says
  /// whether it did. `appKit` is the text view's own move over the text held: a plain move that
  /// ends there is left to it, and a Shift move runs it first, because the end of the selection
  /// that stays is the one AppKit keeps; `selection` then reads that end.
  @MainActor @discardableResult public func move(
    _ client: EngineClient, from held: FileReadResult?, shift extending: Bool,
    _ appKit: () -> Void, _ selection: () -> SoyehtProtocol.TextRange?
  ) -> Bool {
    let further = held.map { !isHeld(by: $0) } ?? false
    if extending || !further { appKit() }
    guard further, let fileId = held?.file.fileId else { return false }
    let selected = extending ? selection() : nil
    Task {
      do {
        try await reach(fileId, in: client, extending: selected)
      } catch {
        client.reportEditorFailure(error, fileId: fileId, requested: true)
      }
    }
    return true
  }

  /// Goes to the boundary as to any line of the file, reading the page that holds it when the
  /// loaded one does not. Only that page is read, however long the file is. A selection is read
  /// with the last full page of the file (the first, going up), so that it holds as much as one
  /// page can.
  @MainActor func reach(
    _ fileId: String, in client: EngineClient, extending selection: SoyehtProtocol.TextRange?
  ) async throws {
    await client.settleEditorWrites(fileId)
    guard let file = client.editorFiles[fileId]?.file else { throw ClientFailure.invalidSnapshot }
    client.editorFiles[fileId]?.selectionNotice = nil
    let last = max(file.lineCount, 1) - 1
    let pageLines = EditorViewportPaging.pageLines
    // The page a selection is read from, and the other line it has to hold.
    var reading: UInt32?
    var other: UInt32?
    if let selection {
      let lastPage = max(file.lineCount, pageLines) - pageLines
      reading = self == .start ? 0 : lastPage
      other =
        self == .start
        ? min(selection.end.line, pageLines - 1) : min(max(selection.start.line, lastPage), last)
    }
    try await client.showEditorTarget(
      EditorNavigationTarget(
        id: UUID().uuidString, fileId: fileId,
        position: TextPosition(line: self == .start ? 0 : last, column: self == .start ? 0 : .max),
        boundary: self),
      reading: reading, and: other)
    // The selection is named once the page says how much of it that page holds.
    // A later page request may have won; then there is nothing to select in.
    guard let selection, let page = client.editorFiles[fileId]?.viewport, isHeld(by: page) else {
      return
    }
    client.editorNavigationTarget = target(in: page, extending: selection)
    client.editorFiles[fileId]?.selectionNotice = notice(in: page, extending: selection)
  }

  /// What the pane says when the end that stays is outside `page`, so the selection is shorter
  /// than the keys asked for.
  func notice(in page: FileReadResult, extending selection: SoyehtProtocol.TextRange)
    -> EditorSelectionNotice?
  {
    let cut =
      self == .start ? selection.end.line >= page.toLine : selection.start.line < page.fromLine
    guard cut else { return nil }
    let count = page.toLine - page.fromLine
    let which = self == .start ? "first" : "last"
    let lines = count == 1 ? "line" : "\(count.formatted()) lines"
    return EditorSelectionNotice(
      text: "Selected the \(which) \(lines). A selection holds one page of the file.",
      lines: page.fromLine...max(page.fromLine, page.toLine - 1))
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

/// The sentence of the status line about the selection a boundary move made. It stays while
/// that selection does.
public struct EditorSelectionNotice: Sendable, Equatable {
  public let text: String
  /// The first and last line of the selection the sentence speaks of.
  let lines: ClosedRange<UInt32>
  /// The view has applied that selection: only from then on does another one end the sentence.
  var shown = false

  /// The view's selection changed. `selection` is read only when there is a sentence to keep or
  /// drop, so a key costs nothing more without one.
  @MainActor public static func follow(
    in client: EngineClient, _ fileId: String, _ selection: () -> SoyehtProtocol.TextRange?
  ) {
    guard var notice = client.editorFiles[fileId]?.selectionNotice else { return }
    if selection().map({ $0.start.line...max($0.start.line, $0.end.line) }) == notice.lines {
      guard !notice.shown else { return }
      notice.shown = true
      client.editorFiles[fileId]?.selectionNotice = notice
    } else if notice.shown {
      client.editorFiles[fileId]?.selectionNotice = nil
    }
  }
}
