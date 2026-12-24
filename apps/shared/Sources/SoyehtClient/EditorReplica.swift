import Foundation
import SoyehtProtocol

public struct EditorFileView: Sendable {
  public var file: FileDocument
  public var viewport: FileReadResult?
  public var changedLines: [UInt32]
  public var lastSavedBy: FileAuthor?
  public var conflict: FileConflictEvent?
  /// Why the engine could not save the file, when it could not.
  public var saveStatus = EditorSaveStatus()
  public var diagnostics: [FileDiagnostic]
  public var diagnosticRevision: String?
  public var agentCursors: [String: EditorAgentCursorEvent]
  public var review: EditorReviewRequestedEvent?
  /// Said when a selection to an end of the file holds less than the keys asked for.
  public var selectionNotice: EditorSelectionNotice?
  /// How many lines were asked for when the viewport was read; nil for the page `file.open`
  /// returned, which is a short one by choice.
  public var viewportRequestedLines: UInt32?
  /// The diff against HEAD, read after the text is shown (`EngineClient.loadEditorDiff`).
  public var diff: EditorDiffState = .none
  /// Why the engine does not take what was typed, when it does not; the pane says it.
  public internal(set) var refusal: EditorEditRefusal?
  /// Whether the pane asks if the refused edits are to be given up.
  public internal(set) var asksToDiscard = false
  /// The revision of the text on screen while the engine has another: after a snapshot, until
  /// the page is read again. An edit typed in between is an edit of this one.
  var textRevision: String?
  /// How many times the person gave up typed text: the page that follows is another text, also
  /// when its revision is the one that was on screen.
  var textDiscards = 0

  public init(file: FileDocument, viewport: FileReadResult? = nil) {
    self.file = file
    self.viewport = viewport
    changedLines = []
    lastSavedBy = nil
    conflict = nil
    diagnostics = []
    diagnosticRevision = nil
    agentCursors = [:]
    review = nil
    viewportRequestedLines = nil
  }

  /// `file` as a snapshot gives it, with the page `held` has: a view that stays on screen keeps
  /// its text, its scroll position, its caret and the keyboard. What belongs to one revision
  /// stays while the revision does.
  init(file: FileDocument, keepingPageOf held: EditorFileView) {
    self.init(file: file, viewport: held.viewport)
    viewportRequestedLines = held.viewportRequestedLines
    refusal = held.refusal
    asksToDiscard = held.asksToDiscard
    textDiscards = held.textDiscards
    selectionNotice = held.selectionNotice
    let shown = held.textRevision ?? held.file.revision
    if shown == file.revision {
      diagnostics = held.diagnostics
      diagnosticRevision = held.diagnosticRevision
      if held.readyDiff != nil { diff = held.diff }
    } else {
      textRevision = shown
    }
  }
}

/// Which end of the engine-owned edit history a replay walks.
public enum EditorHistoryDirection: Sendable {
  case undo
  case redo

  var method: RequestMethod {
    switch self {
    case .undo: .fileUndo
    case .redo: .fileRedo
    }
  }
}

extension EngineClient {
  public var selectedEditorFile: EditorFileView? {
    guard let paneId = selectedPaneId else { return nil }
    return editorFiles.values.first { $0.file.paneId == paneId }
  }

  func applyEditorSnapshot(_ sections: [String: [JsonValue]], panes: [Pane]) throws {
    let livePanes = Set(
      panes.lazy.filter { $0.mode == .editor || $0.mode == .writing }.map(\.paneId))
    var replacement: [String: EditorFileView] = [:]
    for value in sections["files"] ?? [] {
      let file = try value.decoded(FileDocument.self)
      guard livePanes.contains(file.paneId) else { throw ClientFailure.invalidSnapshot }
      replacement[file.fileId] =
        editorFiles[file.fileId].map { EditorFileView(file: file, keepingPageOf: $0) }
        ?? EditorFileView(file: file)
      if hasUnacknowledgedEdits(file.fileId) { replacement[file.fileId]?.file.dirty = true }
    }
    for fileId in editorWriteQueues.keys where replacement[fileId] == nil {
      dropEditorWrites(fileId, path: editorFiles[fileId]?.file.path)
    }
    editorFiles = replacement
    if let target = editorNavigationTarget, replacement[target.fileId] == nil {
      editorNavigationTarget = nil
    }
  }

  func applyEditorEvent(_ eventName: EventName, _ params: JsonValue) throws {
    switch eventName {
    case .fileChangedOnDisk:
      let event = try params.decoded(FileChangedOnDiskEvent.self)
      updateEditor(event.fileId) {
        $0.file.diskRevision = event.diskRevision
        $0.changedLines = event.changedLines
      }
      scheduleEditorReload(event.fileId)
    case .fileSaved:
      let event = try params.decoded(FileSavedEvent.self)
      upsertEditor(event.file) {
        $0.lastSavedBy = event.by
        $0.changedLines = []
        $0.conflict = nil
        $0.saveStatus.saved()
      }
      scheduleEditorReload(event.file.fileId)
    case .fileSaveFailed:
      let event = try params.decoded(FileSaveFailedEvent.self)
      updateEditor(event.fileId) { $0.saveStatus.told(event.reason) }
    case .fileConflict:
      let event = try params.decoded(FileConflictEvent.self)
      updateEditor(event.fileId) {
        $0.file.revision = event.draftRevision
        $0.file.diskRevision = event.diskRevision
        $0.file.conflicted = true
        $0.conflict = event
      }
    case .lspDiagnostics:
      let event = try params.decoded(LspDiagnosticsEvent.self)
      updateEditor(event.fileId) {
        guard $0.file.revision == event.revision else { return }
        $0.diagnostics = event.items
        $0.diagnosticRevision = event.revision
      }
    case .editorAgentCursor:
      let event = try params.decoded(EditorAgentCursorEvent.self)
      updateEditor(event.fileId) { $0.agentCursors[event.paneId] = event }
    case .editorReviewRequested:
      let event = try params.decoded(EditorReviewRequestedEvent.self)
      updateEditor(event.fileId) {
        guard $0.file.revision == event.revision else { return }
        $0.review = event.hunks.isEmpty ? nil : event
      }
    case .editorTabsUpdated, .projectEntryRenamed, .projectTreeChanged:
      try applyEditorWorkspaceEvent(eventName, params)
    default: break
    }
  }

  func discardEditorPane(_ paneId: String) {
    let discardedFileIds = Set(
      editorFiles.values.lazy.filter { $0.file.paneId == paneId }.map(\.file.fileId))
    for fileId in discardedFileIds {
      // A read still on its way finds its turn gone, and the clock never gives it out again.
      editorRefreshTasks[fileId]?.cancel()
      editorRefreshTasks[fileId] = nil
      editorRefreshGeneration[fileId] = nil
      editorPageTurns[fileId] = nil
      editorCommandReads[fileId] = nil
      editorDroppedScrolls[fileId] = nil
      dropEditorWrites(fileId, path: editorFiles[fileId]?.file.path)
    }
    backgroundLoads[.editorPane(paneId: paneId)] = nil
    editorFiles = editorFiles.filter { $0.value.file.paneId != paneId }
    if let target = editorNavigationTarget, discardedFileIds.contains(target.fileId) {
      editorNavigationTarget = nil
    }
  }

  @discardableResult
  public func openEditorFile(
    workspaceId: String, path: String, line: UInt32? = nil, column: UInt32? = nil,
    preview: Bool = false
  ) async throws -> FileOpenResult {
    let result = try await mutation(
      .fileOpen,
      FileOpenParams(
        workspaceId: workspaceId, path: path, line: line, column: column,
        preview: preview ? true : nil, idempotencyKey: UUID().uuidString)
    ).decoded(FileOpenResult.self)
    upsertPane(result.pane)
    acceptEditorRead(result.viewport)
    if line != nil || column != nil {
      editorNavigationTarget = EditorNavigationTarget(
        id: UUID().uuidString, fileId: result.file.fileId,
        position: TextPosition(line: result.viewport.fromLine, column: column ?? 0))
    } else {
      editorNavigationTarget = nil
    }
    activateEditorTab(result.pane.paneId)
    return result
  }

  @discardableResult
  public func readEditorFile(
    fileId: String, revision: String? = nil, source: EditorContentSource? = nil,
    versionId: String? = nil, fromLine: UInt32, lineCount: UInt32
  ) async throws -> FileReadResult {
    let result = try await request(
      .fileRead,
      .encoded(
        FileReadParams(
          fileId: fileId, revision: revision, source: source, versionId: versionId,
          fromLine: fromLine,
          lineCount: min(lineCount, UInt32(ProtocolLimits.editorViewportLines))))
    )
    .decoded(FileReadResult.self)
    acceptEditorRead(result, requested: min(lineCount, UInt32(ProtocolLimits.editorViewportLines)))
    return result
  }

  public func loadEditorViewport(fileId: String, fromLine: UInt32) async throws {
    // Every line that was typed is on the page a paused pane holds (`EditorWriteQueue.shown(in:)`),
    // which scrolls and is copied without the engine; another page would be of another text.
    guard let view = editorFiles[fileId] else { throw ClientFailure.invalidSnapshot }
    // A command's page is about to replace the scroll position, so this one is dropped; the view
    // asks again from where it is when that page is drawn.
    guard editorCommandReads[fileId] == nil else {
      editorDroppedScrolls[fileId] = fromLine
      return
    }
    guard view.takesEdits else { return }
    try await takeEditorPage(fileId, from: fromLine, byCommand: false)
  }

  /// Whether a read asked at `generation` may still replace the text on screen: since then no key
  /// was typed and no change reported, and nothing typed is on its way. Edits that wait here are
  /// no matter: `acceptEditorRead` makes them in the page, or keeps the one that has them.
  private func editorReadIsCurrent(_ fileId: String, _ generation: UInt64) -> Bool {
    editorRefreshGeneration[fileId] ?? 0 == generation && editorWriteTasks[fileId] == nil
  }

  @discardableResult
  private func turnEditorPage(_ fileId: String) -> UInt64 {
    editorReadClock &+= 1
    editorPageTurns[fileId] = editorReadClock
    return editorReadClock
  }

  /// Reads the page from `start`, takes it and gives it back as it is shown. Of two requests of
  /// one kind for a file, scroll or command, the later one wins and the earlier gives up. A key
  /// typed or a change reported while the read was on its way asks again, after the writes: an
  /// answer without that key would take it off the screen. The read names no revision, so a file
  /// someone else has changed answers with its new one instead of refusing. Nil when nothing was
  /// taken. A page that has no place for the edits held here is not: a command of the person says
  /// so, and a scroll stays where it is.
  @discardableResult
  private func takeEditorPage(_ fileId: String, from start: UInt32, byCommand: Bool)
    async throws -> FileReadResult?
  {
    let turn = turnEditorPage(fileId)
    if byCommand { sendAgainWhatWasUnanswered(fileId) }
    while editorFiles[fileId] != nil {
      await settleEditorWrites(fileId)
      guard editorPageTurns[fileId] == turn else { break }
      // A key that came meanwhile is written first.
      if editorWriteTasks[fileId] != nil { continue }
      if hasUnacknowledgedEdits(fileId), !connected { throw ClientFailure.disconnected }
      guard editorFiles[fileId]?.takesEdits != false else {
        return try pageNotTurned(byCommand: byCommand)
      }
      let generation = editorRefreshGeneration[fileId] ?? 0
      let answer: Result<FileReadResult, any Error>
      do {
        answer = .success(
          try await previewEditorFile(
            fileId: fileId, source: .buffer, fromLine: start,
            lineCount: EditorViewportPaging.pageLines))
      } catch {
        answer = .failure(error)
      }
      guard editorPageTurns[fileId] == turn else { break }
      guard editorReadIsCurrent(fileId, generation) else { continue }
      guard acceptEditorRead(try answer.get(), requested: EditorViewportPaging.pageLines) else {
        return try pageNotTurned(byCommand: byCommand)
      }
      // A reload asked meanwhile holds the page this one replaced.
      turnEditorPage(fileId)
      return editorFiles[fileId]?.viewport
    }
    return nil
  }

  /// The page on screen stays, for the edits that are only there.
  private func pageNotTurned(byCommand: Bool) throws -> FileReadResult? {
    guard byCommand else { return nil }
    throw ClientFailure.editorCommand(ClientPolicy.editorEditsHeld)
  }

  @discardableResult
  public func writeEditorFile(
    fileId: String, baseRevision: String, edits: [TextEdit]
  ) async throws -> FileWriteResult {
    guard let actor = connectionActor else { throw ClientFailure.disconnected }
    // A read asked before this write answers without it, and the reload that was due is owed.
    invalidateEditorRefresh(fileId)
    defer { scheduleEditorReload(fileId) }
    let result = try await mutation(
      .fileWrite,
      FileWriteParams(
        fileId: fileId, baseRevision: baseRevision, edits: edits,
        author: FileAuthor(actor: actor, name: "you"), idempotencyKey: UUID().uuidString)
    ).decoded(FileWriteResult.self)
    upsertEditor(result.file) { $0.changedLines = result.changedLines }
    return result
  }

  public func editorHistory(
    _ fileId: String, cursor: String? = nil, limit: UInt32 = 50
  ) async throws -> FileHistoryResult {
    try await request(
      .fileHistory,
      .encoded(FileHistoryParams(fileId: fileId, cursor: cursor, limit: limit))
    )
    .decoded(FileHistoryResult.self)
  }

  public func previewEditorFile(
    fileId: String, revision: String? = nil, source: EditorContentSource,
    versionId: String? = nil,
    fromLine: UInt32 = 0, lineCount: UInt32 = UInt32(ProtocolLimits.editorViewportLines)
  ) async throws -> FileReadResult {
    try await request(
      .fileRead,
      .encoded(
        FileReadParams(
          fileId: fileId, revision: revision, source: source, versionId: versionId,
          fromLine: fromLine,
          lineCount: min(lineCount, UInt32(ProtocolLimits.editorViewportLines))))
    )
    .decoded(FileReadResult.self)
  }

  /// Asks the engine to save the file now, then reads it until it is no longer dirty or the
  /// engine says why it cannot be saved (`saveFailure`, which the pane shows). A save that
  /// takes longer than the wait is neither: the engine goes on, and `file.saved` or
  /// `file.save_failed` tells how it ended.
  public func saveEditorFile(_ fileId: String) async throws {
    try await settleEditorWritesFully(fileId)
    _ = try await request(.fileSave, .encoded(FileSaveParams(fileId: fileId)))
    for _ in 0..<ClientPolicy.editorSaveAttempts {
      try await refreshEditorFile(fileId)
      guard let view = editorFiles[fileId], view.file.dirty, view.saveStatus.failure == nil else {
        return
      }
      try await Task.sleep(for: .milliseconds(ClientPolicy.editorSaveRetryMs))
    }
  }

  public func reloadEditorFile(_ fileId: String) async throws {
    try await settleEditorWritesFully(fileId)
    try await refreshEditorFile(fileId)
  }

  @discardableResult
  public func substituteEditorFile(
    fileId: String, pattern: String, replacement: String, everyMatch: Bool
  ) async throws -> FileWriteResult? {
    guard !pattern.isEmpty else {
      throw ClientFailure.editorCommand("The substitution pattern cannot be empty.")
    }
    try await reloadEditorFile(fileId)
    guard let baseRevision = editorFiles[fileId]?.file.revision else {
      throw ClientFailure.invalidSnapshot
    }
    var fromLine: UInt32 = 0
    var edits: [TextEdit] = []
    while true {
      let page = try await previewEditorFile(
        fileId: fileId, revision: baseRevision, source: .buffer, fromLine: fromLine)
      guard page.file.revision == baseRevision else {
        throw ClientFailure.editorCommand("The file changed before substitution completed.")
      }
      guard
        let pageEdits = EditorVimSubstitution.edits(
          lines: page.lines, pattern: pattern, replacement: replacement,
          everyMatch: everyMatch, remainingLimit: 4096 - edits.count)
      else {
        throw ClientFailure.editorCommand("The substitution exceeds the bounded edit budget.")
      }
      edits.append(contentsOf: pageEdits)
      if page.toLine >= page.file.lineCount { break }
      guard page.toLine > fromLine else {
        throw ClientFailure.editorCommand("The engine returned an incomplete editor page.")
      }
      fromLine = page.toLine
    }
    guard !edits.isEmpty else { return nil }
    guard try JSONEncoder().encode(edits).count <= ProtocolLimits.editorEditBytes else {
      throw ClientFailure.editorCommand("The substitution exceeds the bounded edit budget.")
    }
    let result = try await writeEditorFile(
      fileId: fileId, baseRevision: baseRevision, edits: edits)
    // This read is the reload the write scheduled.
    invalidateEditorRefresh(fileId)
    try await refreshEditorFile(fileId)
    return result
  }

  /// Undoes or redoes the newest edit transaction the engine recorded for this
  /// file, then reloads the page holding the restored text and places the cursor
  /// there. The history is engine-owned, so every paired client shares it.
  @discardableResult
  public func replayEditorHistory(
    _ fileId: String, direction: EditorHistoryDirection
  ) async throws -> FileUndoResult {
    try await settleEditorWritesFully(fileId)
    invalidateEditorRefresh(fileId)
    guard let revision = editorFiles[fileId]?.file.revision else {
      throw ClientFailure.invalidSnapshot
    }
    let result = try await mutation(
      direction.method,
      FileUndoParams(fileId: fileId, baseRevision: revision, idempotencyKey: UUID().uuidString)
    ).decoded(FileUndoResult.self)
    upsertEditor(result.file) { $0.changedLines = result.changedLines }
    guard result.applied else { return result }
    try await reloadEditorPage(fileId, showing: result.cursor?.line)
    if let cursor = result.cursor {
      editorNavigationTarget = EditorNavigationTarget(
        id: UUID().uuidString, fileId: fileId, position: cursor)
    }
    return result
  }

  /// Reloads the page after an engine-side change, moving it only when
  /// `line` lies outside the loaded page.
  func reloadEditorPage(_ fileId: String, showing line: UInt32?) async throws {
    guard let loaded = editorFiles[fileId]?.viewport else { return }
    let fromLine = EditorViewportPaging.landingStart(
      line: line ?? loaded.fromLine, loadedFrom: loaded.fromLine, loadedTo: loaded.toLine,
      askedLines: editorFiles[fileId]?.viewportRequestedLines)
    try await readEditorLines(fileId, from: fromLine, holding: line)
  }

  /// Reads the page from `start`, again from `line` when that page does not hold it: the engine
  /// cut it short, or the file shrank while it was on its way, and then from its last line.
  private func readEditorLines(_ fileId: String, from start: UInt32, holding line: UInt32?)
    async throws
  {
    // Every caller is a command of the person, which no scroll's read may overtake.
    editorCommandReads[fileId, default: 0] += 1
    var drew = false
    defer { endEditorCommandRead(fileId, drew: drew) }
    guard let page = try await takeEditorPage(fileId, from: start, byCommand: true) else { return }
    drew = true
    guard let line else { return }
    let wanted = min(line, max(page.file.lineCount, 1) - 1)
    guard wanted < page.fromLine || wanted >= page.toLine else { return }
    try await takeEditorPage(fileId, from: wanted, byCommand: true)
  }

  /// A command's read has ended. A scroll dropped while it ran is forgotten when a page was
  /// drawn, since the view asks again from where it then is, and asked now when none was.
  func endEditorCommandRead(_ fileId: String, drew: Bool) {
    let left = (editorCommandReads[fileId] ?? 1) - 1
    editorCommandReads[fileId] = left > 0 ? left : nil
    if drew { editorDroppedScrolls[fileId] = nil }
    guard left <= 0, let line = editorDroppedScrolls.removeValue(forKey: fileId) else { return }
    Task {
      // Closed since the command ended: nothing to ask for, and nothing to tell the person.
      guard editorFiles[fileId] != nil else { return }
      do {
        try await loadEditorViewport(fileId: fileId, fromLine: line)
      } catch {
        reportEditorFailure(error, fileId: fileId)
      }
    }
  }

  // A command that names a line counts it in the whole file: the loaded page is only what is
  // drawn.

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
  /// `other` is a second line the page has to hold, for a move with two ends.
  func showEditorTarget(
    _ target: EditorNavigationTarget, reading start: UInt32? = nil, and other: UInt32? = nil
  ) async throws {
    editorNavigationTarget = target
    do {
      try await loadEditorPage(
        target.fileId, holding: target.position.line, and: other, from: start)
    } catch {
      // Left pending, it would move the caret when its line came into view later.
      if editorNavigationTarget?.id == target.id { editorNavigationTarget = nil }
      throw error
    }
    // A later page request won: a target left behind would move the caret whenever its line
    // came into view.
    if editorNavigationTarget?.id == target.id, let view = editorFiles[target.fileId],
      let page = view.viewport
    {
      let line = min(target.position.line, max(view.file.lineCount, 1) - 1)
      if line < page.fromLine || line >= page.toLine { editorNavigationTarget = nil }
    }
  }

  /// Reads the page that holds `line` when the loaded one does not. `start` is the page to read
  /// when the caller knows a better one.
  private func loadEditorPage(
    _ fileId: String, holding line: UInt32, and other: UInt32?, from start: UInt32?
  ) async throws {
    guard let loaded = editorFiles[fileId]?.viewport else { return }
    let lines = [line, other ?? line]
    guard !lines.allSatisfy({ $0 >= loaded.fromLine && $0 < loaded.toLine }) else {
      // The jump needs no page, and a page still on its way for another place must not replace
      // the one it lands in.
      turnEditorPage(fileId)
      editorDroppedScrolls[fileId] = nil
      return
    }
    let landing = EditorViewportPaging.landingStart(
      line: line, loadedFrom: loaded.fromLine, loadedTo: loaded.toLine,
      askedLines: editorFiles[fileId]?.viewportRequestedLines)
    try await readEditorLines(fileId, from: start ?? landing, holding: line)
  }

  @discardableResult
  public func keepEditorDraft(fileId: String, baseRevision: String) async throws
    -> FileWriteResult
  {
    let origin = TextPosition(line: 0, column: 0)
    let editsWaited = editorWriteQueues[fileId]?.halt == .conflict
    if let kept = try await releaseEditsHeldByConflict(fileId) { return kept }
    let current = editsWaited ? editorFiles[fileId]?.file.revision : nil
    return try await writeEditorFile(
      fileId: fileId, baseRevision: current ?? baseRevision,
      edits: [TextEdit(range: TextRange(start: origin, end: origin), text: "")])
  }

  @discardableResult
  public func revertEditorFile(
    _ fileId: String, versionId: String, baseRevision: String
  ) async throws -> FileRevertResult {
    try await settleEditorWritesFully(fileId)
    let result = try await mutation(
      .fileRevert,
      FileRevertParams(
        fileId: fileId, versionId: versionId, baseRevision: baseRevision,
        idempotencyKey: UUID().uuidString)
    ).decoded(FileRevertResult.self)
    upsertEditor(result.file)
    try await refreshEditorFile(fileId)
    return result
  }

  public func searchEditorFiles(
    workspaceId: String, scope: FileSearchScope = .content, query: String,
    replacement: String? = nil, caseSensitive: Bool = false,
    limit: UInt32 = UInt32(ProtocolLimits.editorSearchResults)
  ) async throws -> FileSearchResult {
    // A replacement writes the files themselves.
    if replacement != nil {
      for file in filesWithUnsentEdits where file.workspaceId == workspaceId {
        try await settleEditorWritesFully(file.fileId)
      }
    }
    return try await mutation(
      .fileSearch,
      FileSearchParams(
        workspaceId: workspaceId, scope: scope, query: query, replacement: replacement,
        caseSensitive: caseSensitive,
        limit: min(limit, UInt32(ProtocolLimits.editorSearchResults)),
        idempotencyKey: UUID().uuidString)
    )
    .decoded(FileSearchResult.self)
  }

  public func editorSymbols(fileId: String, revision: String) async throws -> FileSymbolsResult {
    try await request(
      .fileSymbols, .encoded(FileSymbolsParams(fileId: fileId, revision: revision))
    ).decoded(FileSymbolsResult.self)
  }

  public func editorDefinition(
    fileId: String, revision: String, position: TextPosition
  ) async throws -> FileDefinitionResult {
    try await request(
      .fileDefinition,
      .encoded(FilePositionParams(fileId: fileId, revision: revision, position: position))
    ).decoded(FileDefinitionResult.self)
  }

  public func editorReferences(
    fileId: String, revision: String, position: TextPosition
  ) async throws -> FileReferencesResult {
    try await request(
      .fileReferences,
      .encoded(FilePositionParams(fileId: fileId, revision: revision, position: position))
    ).decoded(FileReferencesResult.self)
  }

  public func editorDiff(fileId: String, revision: String) async throws -> FileDiffResult {
    try await request(
      .fileDiff, .encoded(FileDiffParams(fileId: fileId, revision: revision))
    ).decoded(FileDiffResult.self)
  }

  @discardableResult
  public func acceptEditorReview(
    fileId: String, hunkId: String, baseRevision: String
  ) async throws -> EditorReviewResult {
    try await resolveEditorReview(
      method: .editorReviewAccept, fileId: fileId, hunkId: hunkId,
      baseRevision: baseRevision)
  }

  @discardableResult
  public func rejectEditorReview(
    fileId: String, hunkId: String, baseRevision: String
  ) async throws -> EditorReviewResult {
    try await resolveEditorReview(
      method: .editorReviewReject, fileId: fileId, hunkId: hunkId,
      baseRevision: baseRevision)
  }

  public func commentOnEditorReview(
    fileId: String, range: SoyehtProtocol.TextRange, body: String
  ) async throws -> EditorReviewCommentResult {
    try await mutation(
      .editorReviewComment,
      EditorReviewCommentParams(
        fileId: fileId, range: range, body: body, idempotencyKey: UUID().uuidString)
    ).decoded(EditorReviewCommentResult.self)
  }

  public func languageServerStatus(
    workspaceId: String? = nil, language: EditorLanguage? = nil
  ) async throws -> LspStatusResult {
    try await request(
      .lspStatus, .encoded(LspStatusParams(workspaceId: workspaceId, language: language))
    ).decoded(LspStatusResult.self)
  }

  @discardableResult
  public func formatEditorFile(_ fileId: String) async throws -> FileFormatResult {
    try await settleEditorWritesFully(fileId)
    guard let revision = editorFiles[fileId]?.file.revision else {
      throw ClientFailure.invalidSnapshot
    }
    let result = try await mutation(
      .fileFormat,
      FileFormatParams(
        fileId: fileId, baseRevision: revision, idempotencyKey: UUID().uuidString)
    ).decoded(FileFormatResult.self)
    upsertEditor(result.file)
    try await refreshEditorFile(fileId)
    return result
  }

  @discardableResult
  public func openEditorLocation(_ location: FileLocation) async throws -> FileOpenResult {
    try await openEditorFile(
      workspaceId: location.workspaceId, path: location.path, line: location.range.start.line,
      column: location.range.start.column)
  }

  /// Reads the loaded page again. An answer that a key, a change or another page overtook is not
  /// shown; the reload asks again.
  private func refreshEditorFile(_ fileId: String) async throws {
    guard editorFiles[fileId]?.viewport != nil else { return }
    let generation = editorRefreshGeneration[fileId] ?? 0
    // No turn yet means no page read on its way, so taking one overtakes nothing.
    let turn = editorPageTurns[fileId] ?? turnEditorPage(fileId)
    // Asked while a write is queued or running, the answer may not hold it: not asked at all.
    if !hasUnacknowledgedEdits(fileId), editorReadIsCurrent(fileId, generation) {
      guard let page = try await readHeldEditorPage(fileId) else { return }
      if editorReadIsCurrent(fileId, generation), editorPageTurns[fileId] == turn {
        acceptEditorRead(page)
        return
      }
    }
    // A cancelled reload has been replaced or dropped by whoever cancelled it.
    if !Task.isCancelled { scheduleEditorReload(fileId) }
  }

  /// Reads the page the replica holds again, as many lines from the same one; the last ones when
  /// the file has become too short for it. Nil when it holds none.
  func readHeldEditorPage(_ fileId: String) async throws -> FileReadResult? {
    guard let page = editorFiles[fileId]?.viewport else { return nil }
    let count = max(1, page.toLine - page.fromLine)
    do {
      return try await previewEditorFile(
        fileId: fileId, source: .buffer, fromLine: page.fromLine, lineCount: count)
    } catch ClientFailure.remote where page.fromLine > 0 {
      let start = try await previewEditorFile(fileId: fileId, source: .buffer, lineCount: count)
      let total = start.file.lineCount
      guard total > start.toLine else { return start }
      return try await previewEditorFile(
        fileId: fileId, source: .buffer, fromLine: total - min(total, count), lineCount: count)
    }
  }

  func scheduleEditorReload(_ fileId: String) {
    guard connected, editorFiles[fileId]?.viewport != nil else { return }
    let generation = nextEditorRefreshGeneration(fileId)
    editorRefreshTasks[fileId]?.cancel()
    editorRefreshTasks[fileId] = Task { [weak self] in
      do { try await Task.sleep(for: .milliseconds(180)) } catch { return }
      guard let self else { return }
      await self.settleEditorWrites(fileId)
      guard self.editorReadIsCurrent(fileId, generation), !self.hasUnacknowledgedEdits(fileId)
      else { return }
      do {
        try await self.refreshEditorFile(fileId)
      } catch is CancellationError {} catch {
        guard self.editorRefreshGeneration[fileId] == generation else { return }
        let folderGone =
          self.editorFiles[fileId].map {
            self.noteMissingWorkspaceFolder(error, workspaceId: $0.file.workspaceId)
          } ?? false
        if !folderGone { self.settleUnrequested(error, kind: "editor_reload", key: fileId) }
      }
      if self.editorRefreshGeneration[fileId] == generation {
        self.editorRefreshTasks[fileId] = nil
      }
    }
  }

  func invalidateEditorRefresh(_ fileId: String) {
    _ = nextEditorRefreshGeneration(fileId)
    editorRefreshTasks[fileId]?.cancel()
    editorRefreshTasks[fileId] = nil
  }

  private func nextEditorRefreshGeneration(_ fileId: String) -> UInt64 {
    editorReadClock &+= 1
    editorRefreshGeneration[fileId] = editorReadClock
    return editorReadClock
  }

  /// Takes a read. `requested` is how many lines it asked for; a read that does not say (the
  /// page `file.open` returns, a reload of the loaded page) keeps what the page it replaces had.
  /// False when the page on screen stays, for edits that have no place in the read.
  @discardableResult
  func acceptEditorRead(_ result: FileReadResult, requested: UInt32? = nil) -> Bool {
    let holdsNone = editorFiles[result.file.fileId]?.viewport == nil
    let page = pageKeepingEdits(result) ?? (holdsNone ? result : nil)
    upsertEditor(result.file) {
      $0.saveStatus.read(result)
      guard let page else { return }
      if let requested {
        $0.viewportRequestedLines = requested
      } else if $0.viewport?.fromLine != result.fromLine {
        $0.viewportRequestedLines = nil
      }
      $0.viewport = page
      $0.textRevision = nil
    }
    return page != nil
  }

  func upsertEditor(
    _ file: FileDocument, update: (inout EditorFileView) -> Void = { _ in }
  ) {
    var view = editorFiles[file.fileId] ?? EditorFileView(file: file)
    if view.diagnosticRevision != file.revision {
      view.diagnostics = []
      view.diagnosticRevision = nil
    }
    if view.review?.revision != file.revision { view.review = nil }
    view.file = file
    view.file.dirty = file.dirty || hasUnacknowledgedEdits(file.fileId)
    update(&view)
    if view.refusal == .full, !hasUnacknowledgedEdits(file.fileId) { view.refusal = nil }
    editorFiles[file.fileId] = view
    synchronizeWritingFile(file)
    // Another client made the choice that edits typed here waited for.
    if !file.conflicted, connected, editorWriteQueues[file.fileId]?.halt == .conflict {
      releaseEditorWrites(file.fileId)
    }
  }

  func updateEditor(_ fileId: String, update: (inout EditorFileView) -> Void) {
    guard var view = editorFiles[fileId] else { return }
    update(&view)
    editorFiles[fileId] = view
  }

  private func resolveEditorReview(
    method: RequestMethod, fileId: String, hunkId: String, baseRevision: String
  ) async throws -> EditorReviewResult {
    try await settleEditorWritesFully(fileId)
    let result = try await mutation(
      method,
      EditorReviewParams(
        fileId: fileId, hunkId: hunkId, baseRevision: baseRevision,
        idempotencyKey: UUID().uuidString)
    ).decoded(EditorReviewResult.self)
    upsertEditor(result.file)
    try await refreshEditorFile(fileId)
    return result
  }
}
