import Foundation
import SoyehtProtocol

/// What an editor pane has to show before its text is on screen. A pane is never left on a
/// spinner: the read is bounded by the request timeout, and a read that fails is a state with
/// a reason, retried by `loadEditorPane`: the person sees content, or an error with a retry.
public enum EditorPaneLoad: Equatable, Sendable {
  case loading
  case ready
  case failed(String)
}

/// What an editor pane knows of its file's diff against HEAD. The text never waits for it: the
/// diff is asked for only once a page is held, and the gutter shows it when it arrives.
public enum EditorDiffState: Sendable {
  case none
  case loading(revision: String)
  case ready(FileDiffResult)
  case failed(revision: String, reason: String)

  /// The revision this state was asked for or answers; nil before any ask.
  var revision: String? {
    switch self {
    case .none: nil
    case .loading(let revision): revision
    case .ready(let result): result.revision
    case .failed(let revision, _): revision
    }
  }
}

extension EditorFileView {
  /// The diff of the revision the pane shows, once it has arrived.
  public var readyDiff: FileDiffResult? {
    guard case .ready(let result) = diff, result.revision == file.revision else { return nil }
    return result
  }

  /// Why the diff of the revision the pane shows could not be read.
  public var diffProblem: String? {
    guard case .failed(let revision, let reason) = diff, revision == file.revision else {
      return nil
    }
    return reason
  }
}

extension EngineClient {
  /// "Save again": the engine forgets the failure, tries at once and creates a file that is gone.
  public func saveEditorFileAgain(_ fileId: String) {
    perform { try await self.saveEditorFile(fileId) }
  }

  /// The state of a pane's first page: ready once a page is held, failed once the last read
  /// said why it could not, loading while one is on its way.
  public func editorPaneLoad(_ paneId: String) -> EditorPaneLoad {
    if editorFiles.values.contains(where: { $0.file.paneId == paneId && $0.viewport != nil }) {
      return .ready
    }
    if let reason = loadFailure(.editorPane(paneId: paneId)) { return .failed(reason) }
    return .loading
  }

  /// Reads the page an editor pane shows. A pane whose file this client does not hold (its
  /// creation event named none) finds the file in the engine's tab list first. Nothing here
  /// throws: a failure is the pane's state, and never ends the connection that asked.
  ///
  /// `refreshing` reads the page again when one is held, as when the pane is selected or the
  /// connection is new; a view that only wants a page to exist passes false.
  public func loadEditorPane(_ paneId: String, refreshing: Bool = true) async {
    let load = BackgroundLoad.editorPane(paneId: paneId)
    backgroundLoads[load, default: BackgroundLoadRecord()].failure = nil
    await performBackground(load) { [self] in
      try await readEditorPage(paneId, refreshing: refreshing)
    }.value
  }

  private func readEditorPage(_ paneId: String, refreshing: Bool) async throws {
    guard let pane = panes.first(where: { $0.paneId == paneId && $0.mode == .editor }) else {
      return
    }
    if let view = editorFiles.values.first(where: { $0.file.paneId == paneId }) {
      if view.viewport == nil {
        try await readFirstEditorPage(view.file.fileId)
      } else if refreshing {
        await settleEditorWrites(view.file.fileId)
        try await refreshEditorFile(view.file.fileId)
      }
      return
    }
    try await loadEditorTabs(workspaceId: pane.workspaceId)
    guard
      let tab = editorWorkspace.tabs[pane.workspaceId]?.first(where: { $0.paneId == paneId })
    else {
      throw ClientFailure.editorCommand(ClientPolicy.editorNoFile)
    }
    try await readFirstEditorPage(tab.fileId)
  }

  private func readFirstEditorPage(_ fileId: String) async throws {
    try await readEditorFile(
      fileId: fileId, fromLine: 0, lineCount: EditorViewportPaging.pageLines)
  }

  /// Reads the page the replica holds again; nil when it holds none.
  func readHeldEditorPage(_ fileId: String) async throws -> FileReadResult? {
    guard let page = editorFiles[fileId]?.viewport else { return nil }
    return try await fullEditorPage(fileId, from: page.fromLine)
  }

  /// The text the engine holds from `start` on, as many lines as a page has: an edit may have
  /// added lines to the page that is loaded, and the caret is on one of them. A file that got too
  /// short for it is read from where its last page starts.
  func fullEditorPage(_ fileId: String, from start: UInt32) async throws -> FileReadResult {
    let count = EditorViewportPaging.pageLines
    do {
      return try await previewEditorFile(
        fileId: fileId, source: .buffer, fromLine: start, lineCount: count)
    } catch ClientFailure.remote(ErrorKind.invalid_params.rawValue, _, _) where start > 0 {
      let first = try await previewEditorFile(fileId: fileId, source: .buffer, lineCount: count)
      let total = first.file.lineCount
      guard total > first.toLine else { return first }
      return try await previewEditorFile(
        fileId: fileId, source: .buffer, fromLine: total - min(total, count), lineCount: count)
    }
  }

  /// How long a revision stays unchanged before its diff is read: typing, or a file that the
  /// person is passing over, asks for none.
  static let editorDiffSettleMilliseconds = 120

  /// Reads the diff of a file's current revision, once per revision. Nothing is asked before the
  /// file's first page is held, and a revision that was asked for (or answered, or refused) is
  /// not asked again when a pane appears again. A cancelled caller leaves no mark, so the next
  /// one asks; a request that left already ends in the replica, whoever waits for it.
  public func loadEditorDiff(fileId: String) async {
    guard wantsEditorDiff(fileId) != nil else { return }
    do {
      try await Task.sleep(for: .milliseconds(Self.editorDiffSettleMilliseconds))
    } catch { return }
    guard let revision = wantsEditorDiff(fileId) else { return }
    updateEditor(fileId) { $0.diff = .loading(revision: revision) }
    do {
      let result = try await editorDiff(fileId: fileId, revision: revision)
      updateEditor(fileId) {
        if $0.file.revision == result.revision {
          $0.diff = .ready(result)
        } else if $0.diff.revision == revision {
          $0.diff = .none
        }
      }
    } catch {
      if let workspaceId = editorFiles[fileId]?.file.workspaceId {
        noteMissingWorkspaceFolder(error, workspaceId: workspaceId)
      }
      updateEditor(fileId) {
        if $0.diff.revision == revision {
          $0.diff = .failed(revision: revision, reason: error.localizedDescription)
        }
      }
    }
  }

  /// The revision whose diff should be asked for now, or nil when its page is not held yet or
  /// the revision was already asked for.
  private func wantsEditorDiff(_ fileId: String) -> String? {
    guard let held = editorFiles[fileId], held.viewport != nil,
      held.diff.revision != held.file.revision
    else { return nil }
    return held.file.revision
  }

  // Where the page and the person's caret meet (`EditorCaretKeeper`).

  /// Whether an editor pane asks for another page. Without a connection none comes, and while the
  /// engine refuses what was typed the page with that text stays.
  public func readsEditorPages(_ fileId: String) -> Bool {
    connected && editorFiles[fileId]?.takesEdits == true
  }

  /// Reads the page that holds the caret's line. False when it could not be read, or when a later
  /// request for another page won.
  func bringEditorCaret(_ fileId: String, to caret: TextPosition) async -> Bool {
    do {
      try await goToEditorLine(fileId, line: caret.line, column: caret.column)
    } catch {
      ClientDiagnostics.reportOnce("editor_caret_page_failed", key: fileId, error: error)
      return false
    }
    return editorPage(fileId, holds: caret)
  }

  /// Whether typed text waits here with nothing sending it.
  func holdsEditorEdits(_ fileId: String) -> Bool {
    hasUnacknowledgedEdits(fileId) && editorWriteTasks[fileId] == nil
  }

  /// Whether the page the client holds has the line of `caret`, or the last one of a file that got
  /// shorter than that.
  func editorPage(_ fileId: String, holds caret: TextPosition?) -> Bool {
    guard let caret, let page = editorFiles[fileId]?.viewport else { return false }
    return page.holds(min(caret.line, max(page.file.lineCount, 1) - 1))
  }

  /// Drops the jump to `place`, which the person moved the caret away from before it landed.
  func forgetEditorTarget(_ fileId: String, at place: TextPosition) {
    guard let target = editorNavigationTarget, target.fileId == fileId,
      (target.position.line, target.position.column) == (place.line, place.column)
    else { return }
    editorNavigationTarget = nil
  }

  /// What an editor pane says of the connection while there is none: also that a key has no place,
  /// when the caret is not on the page the pane has. A pane that takes no edits says why itself.
  public func editorConnectionNotice(_ view: EditorFileView, caret: TextPosition?) -> String? {
    guard !connected, view.takesEdits, let caret, view.viewport?.holds(caret.line) == false
    else { return editorConnectionNotice }
    return ClientPolicy.editorNotConnectedCaretAway
  }
}

extension FileReadResult {
  fileprivate func holds(_ line: UInt32) -> Bool { line >= fromLine && line < toLine }
}
