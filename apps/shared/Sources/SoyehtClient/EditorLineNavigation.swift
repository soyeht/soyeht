import Foundation
import SoyehtProtocol

/// A command that names a line (Go to Line, a symbol) counts it in the whole file: the loaded
/// page is only what is drawn.
extension EngineClient {
  /// Puts the caret on `line` of the file and shows it. A line past the end is the last one.
  public func goToEditorLine(_ fileId: String, line: UInt32, column: UInt32 = 0) async throws {
    await settleEditorWrites(fileId)
    guard let file = editorFiles[fileId]?.file else { throw ClientFailure.invalidSnapshot }
    let position = TextPosition(line: min(line, max(file.lineCount, 1) - 1), column: column)
    try await showEditorTarget(
      EditorNavigationTarget(id: UUID().uuidString, fileId: fileId, position: position))
  }

  /// Names the target before its page is read, so the view gets both together: a page without
  /// its target is scrolled where the last one was, and the view asks for the page of that
  /// place instead. `start` is the page to read for it when the caller knows a better one.
  func showEditorTarget(_ target: EditorNavigationTarget, reading start: UInt32? = nil)
    async throws
  {
    editorNavigationTarget = target
    do {
      try await loadEditorPage(target.fileId, holding: target.position.line, from: start)
    } catch {
      // Left pending, it would move the caret when its line came into view later.
      if editorNavigationTarget?.id == target.id { editorNavigationTarget = nil }
      throw error
    }
  }

  /// Reads the page that holds `line` when the loaded one does not, and returns it; nil when
  /// nothing had to be read.
  @discardableResult
  func loadEditorPage(
    _ fileId: String, holding line: UInt32, from start: UInt32? = nil, revision: String? = nil
  ) async throws -> FileReadResult? {
    guard let loaded = editorFiles[fileId]?.viewport,
      line < loaded.fromLine || line >= loaded.toLine
    else { return nil }
    let landing = EditorViewportPaging.landingStart(
      line: line, loadedFrom: loaded.fromLine, loadedTo: loaded.toLine,
      askedLines: editorFiles[fileId]?.viewportRequestedLines)
    return try await readEditorPage(
      fileId, from: start ?? landing, holding: line, revision: revision)
  }
}
