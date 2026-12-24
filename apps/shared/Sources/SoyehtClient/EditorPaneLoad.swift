// What a pane asks of its file: loading it, and the person's actions on a file in conflict or
// with a notice (`performFileNotice`, `saveEditorFileAgain`, `resolveEditorConflict` and the
// read that follows a choice).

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

extension EngineClient {
  /// "Save again": the engine forgets the failure, tries at once and creates a file that is gone.
  public func saveEditorFileAgain(_ fileId: String) {
    perform { try await self.saveEditorFile(fileId) }
  }

  /// What a banner's button asks of the engine. `shown` is the file as the banner showed it, so
  /// that a choice names the disk version that was on screen.
  public func performFileNotice(_ action: FileNoticeAction, of shown: FileDocument) {
    switch action {
    // Nothing is asked: the pane that offers it opens both versions itself.
    case .compareVersions: break
    case .keepDraft: perform { try await self.resolveEditorConflict(keeping: .draft, of: shown) }
    case .useDisk: perform { try await self.resolveEditorConflict(keeping: .disk, of: shown) }
    case .saveAgain: saveEditorFileAgain(shown.fileId)
    }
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
      guard view.viewport == nil || refreshing else { return }
      // The conflict may have been ended elsewhere by a text shorter than the page held.
      if view.viewport != nil, view.file.conflicted {
        return try await readAfterConflict(view.file.fileId)
      }
      let held = view.viewport.map { $0.toLine - $0.fromLine }
      _ = try await readEditorFile(
        fileId: view.file.fileId, fromLine: view.viewport?.fromLine ?? 0,
        lineCount: held ?? EditorViewportPaging.pageLines)
      return
    }
    try await loadEditorTabs(workspaceId: pane.workspaceId)
    guard
      let tab = editorWorkspace.tabs[pane.workspaceId]?.first(where: { $0.paneId == paneId })
    else {
      throw ClientFailure.editorCommand(ClientPolicy.editorNoFile)
    }
    _ = try await readEditorFile(
      fileId: tab.fileId, fromLine: 0, lineCount: EditorViewportPaging.pageLines)
  }
}

/// The two texts of a file that changed on disk while a draft of it was open (ADR 0047). Only
/// the person's choice between them, made here, or an event of the engine ends the conflict.
extension EngineClient {
  /// Whether the engine takes a choice (`conflict-choice`): one from before it reads `keep`
  /// over. It is what the engine said when it last greeted this client, so that an engine that
  /// is away is not taken for an old one.
  public var offersConflictChoice: Bool {
    lastOffered?.contains(EngineCapability.conflict_choice.rawValue) == true
  }

  /// Keeps one of the two texts (`file.save` with `keep`). `shown` is the document as it was on
  /// screen when the person chose: the choice names both its draft and its disk version, so a
  /// text that arrived since is never dropped unseen. What the pane shows afterwards is what the
  /// engine answers and then reads, never what was chosen.
  ///
  /// A choice the engine refuses as stale reads the file again: a conflict that is over by then
  /// leaves nothing to say, and one that is still open throws, to be chosen again. It also
  /// throws, with the question open, when the engine cannot be asked or does not take choices.
  /// A choice that was taken does not throw when the read after it fails: whoever asked may be
  /// gone with the question, so the failure is the client's `problem`.
  public func resolveEditorConflict(
    keeping keep: FileConflictChoice, of shown: FileDocument
  ) async throws {
    guard offersConflictChoice else {
      throw ClientFailure.editorCommand(ClientPolicy.editorConflictNotTaken)
    }
    let fileId = shown.fileId
    // What was typed is written first: it is part of the draft, and a choice made on the text
    // before it is refused.
    await settleEditorWrites(fileId)
    do {
      let result = try await request(
        .fileSave,
        .encoded(
          FileSaveParams(
            fileId: fileId, keep: keep, baseRevision: shown.revision,
            diskRevision: shown.diskRevision))
      ).decoded(FileSaveResult.self)
      var answered = result.file
      // The page on screen is still the draft. Its revision moves with the page that is read next,
      // so that a key typed on this one is refused and never lands in the disk text.
      if keep == .disk, let onScreen = editorFiles[fileId]?.file.revision {
        answered.revision = onScreen
      }
      upsertEditor(answered)
      guard !result.file.conflicted else {
        throw ClientFailure.editorCommand(ClientPolicy.editorConflictNotTaken)
      }
      // The text of the file may be another one than the page on screen shows.
      do { try await readAfterConflict(fileId) } catch { problem = error.localizedDescription }
    } catch {
      guard case ClientFailure.remote(ErrorKind.stale_version.rawValue, _, _) = error else {
        throw error
      }
      try await readAfterConflict(fileId)
      if editorFiles[fileId]?.file.conflicted == true {
        throw ClientFailure.editorCommand(ClientPolicy.editorConflictChanged)
      }
    }
  }

  /// Reads the page of the file again, from the top when the text became shorter than the line
  /// the page started at, which the engine refuses.
  func readAfterConflict(_ fileId: String) async throws {
    var fromLine = editorFiles[fileId]?.viewport?.fromLine ?? 0
    if fromLine > 0 {
      let head = try await previewEditorFile(
        fileId: fileId, source: .buffer, fromLine: 0, lineCount: 1)
      if head.file.lineCount <= fromLine { fromLine = 0 }
    }
    _ = try await readEditorFile(
      fileId: fileId, fromLine: fromLine, lineCount: EditorViewportPaging.pageLines)
  }
}
