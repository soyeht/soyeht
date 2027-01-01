import Foundation
import SoyehtProtocol

public struct EditorFileView: Sendable {
  public var file: FileDocument
  public var viewport: FileReadResult?
  public var changedLines: [UInt32] = []
  public var lastSavedBy: FileAuthor?
  public var conflict: FileConflictEvent?
  /// Why the engine could not save the file, when it could not.
  public var saveStatus = EditorSaveStatus()
  public var diagnostics: [FileDiagnostic] = []
  public var diagnosticRevision: String?
  public var agentCursors: [String: EditorAgentCursorEvent] = [:]
  public var review: EditorReviewRequestedEvent?
  /// Said when a selection to an end of the file holds less than the keys asked for.
  public var selectionNotice: EditorSelectionNotice?
  /// How many lines were asked for when the viewport was read; nil for the page `file.open`
  /// returned, which is a short one by choice.
  public var viewportRequestedLines: UInt32?
  /// When the viewport was taken (`EditorPageOrder`), which tells it from an older one.
  public internal(set) var pageRead: UInt64 = 0
  /// The diff against HEAD, read after the text is shown (`EngineClient.loadEditorDiff`).
  public var diff: EditorDiffState = .none
  /// Why the engine does not take what was typed, when it does not; the pane says it.
  public internal(set) var refusal: EditorEditRefusal?
  /// What the pane says of the last command when the engine did not do it or did not say so, until
  /// the next key, the next command or the next connection.
  var commandNotice: String?
  /// Whether the pane asks if the refused edits are to be given up.
  public internal(set) var asksToDiscard = false
  /// The revision of the text on screen while the engine has another: after a snapshot or a
  /// change of another writer, until the page is read again. An edit typed in between is an edit
  /// of this one.
  var textRevision: String?
  /// The lines the last page that took typed text to another place moved.
  public internal(set) var lineMove: EditorLineMove?
  /// How many times the person gave up typed text: the page that follows is another text, also
  /// when its revision is the one that was on screen.
  var textDiscards = 0
  /// Edits of a writing pane were given up, and the page without them was not read yet.
  var awaitedPage: EditorAwaitedPage?
  /// Where the last page the engine cut short ended.
  var cutAt: UInt32?

  public init(file: FileDocument, viewport: FileReadResult? = nil) {
    self.file = file
    self.viewport = viewport
  }

  /// `file` as a snapshot gives it, with the page `held` has: a view that stays on screen keeps
  /// its text, its scroll position, its caret and the keyboard. What belongs to one revision
  /// stays while the revision does.
  init(file: FileDocument, keepingPageOf held: EditorFileView) {
    self.init(file: file, viewport: held.viewport)
    pageRead = held.pageRead
    viewportRequestedLines = held.viewportRequestedLines
    refusal = held.refusal
    // The snapshot does not say why a save failed, and the pane does not read its page again.
    if file.dirty { saveStatus = held.saveStatus }
    asksToDiscard = held.asksToDiscard
    textDiscards = held.textDiscards
    awaitedPage = held.awaitedPage
    lineMove = held.lineMove
    selectionNotice = held.selectionNotice
    let shown = held.textRevision ?? held.file.revision
    if shown == file.revision {
      diagnostics = held.diagnostics
      diagnosticRevision = held.diagnosticRevision
      if held.readyDiff != nil { diff = held.diff }
    } else {
      textRevision = shown
    }
    if held.review?.revision == file.revision { review = held.review }
  }

  /// The engine has `revision` now, and the page on screen is not read again yet.
  mutating func keepTextRevision(before revision: String) {
    if viewport != nil, file.revision != revision { textRevision = textRevision ?? file.revision }
  }
}

/// Which end of the engine-owned edit history a replay walks.
public enum EditorHistoryDirection: Sendable {
  case undo, redo

  var method: RequestMethod { self == .undo ? .fileUndo : .fileRedo }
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
    editorPlaces.keep(only: livePanes)
    writingHistoryHolds = writingHistoryHolds.filter { replacement[$0.key] != nil }
    writingHistoryAsks = writingHistoryAsks.filter { replacement[$0.key] != nil }
    if let target = editorNavigationTarget, replacement[target.fileId] == nil {
      editorNavigationTarget = nil
    }
  }

  func applyEditorEvent(_ eventName: EventName, _ params: JsonValue) throws {
    switch eventName {
    case .fileChangedOnDisk:
      applyFileChangedOnDisk(try params.decoded(FileChangedOnDiskEvent.self))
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
        guard !event.predates($0.file) else { return }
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
        guard isRevision(event.revision, atLeast: $0.file.revision) else { return }
        $0.review = event.hunks.isEmpty ? nil : event
        if event.hunks.isEmpty { $0.agentCursors[event.paneId] = nil }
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
      if let workspaceId = editorFiles[fileId]?.file.workspaceId {
        editorWorkspace.tabsRevision[workspaceId, default: 0] &+= 1
      }
      // A read still on its way finds its turn gone, and the clock never gives it out again.
      editorRefreshTasks[fileId]?.cancel()
      editorRefreshTasks[fileId] = nil
      editorRefreshGeneration[fileId] = nil
      editorPageTurns[fileId] = nil
      editorCommandReads[fileId] = nil
      editorDroppedScrolls[fileId] = nil
      (writingHistoryHolds[fileId], writingHistoryAsks[fileId]) = (nil, nil)
      dropEditorWrites(fileId, path: editorFiles[fileId]?.file.path)
    }
    backgroundLoads[.editorPane(paneId: paneId)] = nil
    editorFiles = editorFiles.filter { $0.value.file.paneId != paneId }
    editorPlaces.forget(paneId)
    if let target = editorNavigationTarget, discardedFileIds.contains(target.fileId) {
      editorNavigationTarget = nil
    }
  }

  @discardableResult
  public func openEditorFile(
    workspaceId: String, path: String, line: UInt32? = nil, column: UInt32? = nil,
    preview: Bool = false
  ) async throws -> FileOpenResult {
    let asked = shownWorkspaceId
    let preview = preview && !previewHasUnsentEdits(in: workspaceId)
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
    rememberEditorTab(result.pane.paneId)
    selectAnswered(result.pane.paneId, in: result.pane.workspaceId, askedFrom: asked)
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

  /// Reads the page a view that scrolls needs. `page` is the one it was worked out from
  /// (`EditorFileView.pageRead`): when another was taken since, the place is of a text that is
  /// about to leave the screen, and the view asks again once the new page is drawn.
  public func loadEditorViewport(
    fileId: String, fromLine: UInt32, scrolledOn page: UInt64? = nil
  ) async throws {
    // Every line that was typed is on the page a paused pane holds (`EditorWriteQueue.shown(in:)`),
    // which scrolls and is copied without the engine; another page would be of another text.
    guard let view = editorFiles[fileId] else { throw ClientFailure.invalidSnapshot }
    // Worked out on a page that was replaced since: neither read nor remembered.
    guard page ?? view.pageRead == view.pageRead else { return }
    // A command's page is about to replace the scroll position, so this one is dropped; the view
    // asks again from where it is when that page is drawn.
    guard editorCommandReads[fileId] == nil else {
      editorDroppedScrolls[fileId] = (line: fromLine, page: view.pageRead)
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
        answer = .success(try await fullEditorPage(fileId, from: start))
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
    let result = try await sendEditorCommand(
      .fileWrite,
      FileWriteParams(
        fileId: fileId, baseRevision: baseRevision, edits: edits,
        author: FileAuthor(actor: actor, name: "you"), idempotencyKey: UUID().uuidString),
      of: fileId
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
    try await takeEditorCommand(fileId)
    try await refreshEditorFile(fileId)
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
    await rereadEditorFile(fileId)
    return result
  }

  /// Undoes or redoes the newest edit transaction the engine recorded for this file, then
  /// reloads the page holding the restored text and places the cursor there.
  @discardableResult
  public func replayEditorHistory(
    _ fileId: String, direction: EditorHistoryDirection
  ) async throws -> FileUndoResult {
    try await takeEditorCommand(fileId)
    var owed = editorRefreshTasks[fileId] != nil
    defer { if owed { scheduleEditorReload(fileId) } }
    invalidateEditorRefresh(fileId)
    guard let view = editorFiles[fileId] else { throw ClientFailure.invalidSnapshot }
    let revision = view.textRevision ?? view.file.revision
    let result: FileUndoResult
    do {
      result = try await sendEditorCommand(
        direction.method,
        FileUndoParams(fileId: fileId, baseRevision: revision, idempotencyKey: UUID().uuidString),
        of: fileId
      ).decoded(FileUndoResult.self)
    } catch {
      guard error.isStaleVersion else { throw error }
      // Somebody else has just changed the file: the person sees that before anything is undone.
      // Not read here: a key that waited for this command is still for the text on screen.
      owed = true
      throw ClientFailure.editorCommand(
        "The file has just changed, so nothing was undone or redone. Try again.")
    }
    upsertEditor(result.file) { $0.changedLines = result.changedLines }
    guard result.applied else { return result }
    owed = true
    try await reloadEditorPage(fileId, showing: result.cursor?.line)
    owed = false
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
    // A page that ends the document is short for that: the engine did not cut it.
    let ends = loaded.toLine >= loaded.file.lineCount
    let fromLine = EditorViewportPaging.landingStart(
      line: line ?? loaded.fromLine, loadedFrom: loaded.fromLine, loadedTo: loaded.toLine,
      askedLines: ends ? nil : editorFiles[fileId]?.viewportRequestedLines)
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
    guard left <= 0, let scroll = editorDroppedScrolls.removeValue(forKey: fileId) else { return }
    Task {
      // Closed since the command ended: nothing to ask for, and nothing to tell the person.
      guard editorFiles[fileId] != nil else { return }
      do {
        try await loadEditorViewport(
          fileId: fileId, fromLine: scroll.line, scrolledOn: scroll.page)
      } catch {
        reportEditorFailure(error, fileId: fileId)
      }
    }
  }

  /// Reads the page that holds `line` when the loaded one does not. `start` is the page to read
  /// when the caller knows a better one.
  func loadEditorPage(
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
  public func revertEditorFile(
    _ fileId: String, versionId: String
  ) async throws -> FileRevertResult {
    try await takeEditorCommand(fileId)
    // Asked now: what was typed and sent just before made a new revision.
    guard let revision = editorFiles[fileId]?.file.revision else {
      throw ClientFailure.invalidSnapshot
    }
    let result = try await sendEditorCommand(
      .fileRevert,
      FileRevertParams(
        fileId: fileId, versionId: versionId, baseRevision: revision,
        idempotencyKey: UUID().uuidString),
      of: fileId
    ).decoded(FileRevertResult.self)
    upsertEditor(result.file)
    await rereadEditorFile(fileId)
    return result
  }

  public func searchEditorFiles(
    workspaceId: String, scope: FileSearchScope = .content, query: String,
    replacement: String? = nil, caseSensitive: Bool = false,
    limit: UInt32 = UInt32(ProtocolLimits.editorSearchResults)
  ) async throws -> FileSearchResult {
    let params = FileSearchParams(
      workspaceId: workspaceId, scope: scope, query: query, replacement: replacement,
      caseSensitive: caseSensitive,
      limit: min(limit, UInt32(ProtocolLimits.editorSearchResults)),
      idempotencyKey: UUID().uuidString)
    guard replacement != nil else {
      return try await mutation(.fileSearch, params).decoded(FileSearchResult.self)
    }
    // A replacement writes the files themselves.
    try await requireEngineAnswer()
    for file in filesWithUnsentEdits where file.workspaceId == workspaceId {
      try await settleEditorWritesFully(file.fileId)
    }
    return try await sendEditorCommand(.fileSearch, params).decoded(FileSearchResult.self)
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
    try await requireEngineAnswer()
    return try await sendEditorCommand(
      .editorReviewComment,
      EditorReviewCommentParams(
        fileId: fileId, range: range, body: body, idempotencyKey: UUID().uuidString)
    ).decoded(EditorReviewCommentResult.self)
  }

  @discardableResult
  public func formatEditorFile(_ fileId: String) async throws -> FileFormatResult {
    try await takeEditorCommand(fileId)
    guard let revision = editorFiles[fileId]?.file.revision else {
      throw ClientFailure.invalidSnapshot
    }
    let result = try await sendEditorCommand(
      .fileFormat,
      FileFormatParams(
        fileId: fileId, baseRevision: revision, idempotencyKey: UUID().uuidString),
      of: fileId
    ).decoded(FileFormatResult.self)
    upsertEditor(result.file)
    await rereadEditorFile(fileId)
    return result
  }

  /// Reads the loaded page again. An answer that a key, a change or another page overtook is not
  /// shown; the reload asks again.
  func refreshEditorFile(_ fileId: String) async throws {
    guard editorFiles[fileId]?.viewport != nil else { return }
    let generation = editorRefreshGeneration[fileId] ?? 0
    // No turn yet means no page read on its way, so taking one overtakes nothing.
    let turn = editorPageTurns[fileId] ?? turnEditorPage(fileId)
    // Asked while a write is running, the answer may not hold it: not asked at all.
    if editorReadIsCurrent(fileId, generation) {
      guard let page = try await readHeldEditorPage(fileId) else { return }
      if editorReadIsCurrent(fileId, generation), editorPageTurns[fileId] == turn {
        acceptEditorRead(page, requested: EditorViewportPaging.pageLines)
        return
      }
    }
    // A cancelled reload has been replaced or dropped by whoever cancelled it.
    if !Task.isCancelled { scheduleEditorReload(fileId) }
  }

  /// The page after a command that the engine did: a read that fails is made again, and is no
  /// failure of the command.
  private func rereadEditorFile(_ fileId: String) async {
    do { try await refreshEditorFile(fileId) } catch { scheduleEditorReload(fileId) }
  }

  func scheduleEditorReload(_ fileId: String) {
    guard connected, editorFiles[fileId]?.viewport != nil else { return }
    let generation = nextEditorRefreshGeneration(fileId)
    editorRefreshTasks[fileId]?.cancel()
    editorRefreshTasks[fileId] = Task { [weak self] in
      do { try await Task.sleep(for: .milliseconds(180)) } catch { return }
      guard let self else { return }
      // However this ends, an entry left here would say that a page is still on its way.
      defer {
        if self.editorRefreshGeneration[fileId] == generation {
          self.editorRefreshTasks[fileId] = nil
        }
      }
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
        let paused = self.pauseWithoutPage(fileId, error)
        if !folderGone, !paused {
          self.settleUnrequested(error, kind: "editor_reload", key: fileId)
        }
        // Typing waits for this page, so an answer that did not come is asked for again.
        if paused, (error as? ClientFailure)?.isTransient == true {
          self.scheduleEditorReload(fileId)
        }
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
  /// page `file.open` returns) keeps what the page it replaces had.
  /// False when the page on screen stays, for edits that have no place in the read.
  @discardableResult
  func acceptEditorRead(_ result: FileReadResult, requested: UInt32? = nil) -> Bool {
    let holdsNone = editorFiles[result.file.fileId]?.viewport == nil
    let page = pageKeepingEdits(result) ?? (holdsNone ? result : nil)
    let awaited = editorFiles[result.file.fileId]?.awaitedPage
    upsertEditor(result.file) {
      $0.saveStatus.read(result)
      guard let page else { return }
      if let requested {
        $0.viewportRequestedLines = requested
      } else if $0.viewport?.fromLine != result.fromLine {
        $0.viewportRequestedLines = nil
      }
      let cut = page.toLine - min(page.fromLine, page.toLine) < ($0.viewportRequestedLines ?? 0)
      if page.toLine < page.file.lineCount, cut { $0.cutAt = page.toLine }
      $0.viewport = page
      $0.pageRead = EditorPageOrder.next()
      $0.textRevision = nil
      $0.awaitedPage = nil
    }
    if page != nil, case .failed(let told) = awaited, problem == told { problem = nil }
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
    if let review = view.review, !isRevision(review.revision, atLeast: file.revision) {
      (view.agentCursors[review.paneId], view.review) = (nil, nil)
    }
    if view.file.revision != file.revision { view.cutAt = nil }
    view.keepTextRevision(before: file.revision)
    view.file = file
    if !file.conflicted { view.conflict = nil }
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

  private func isRevision(_ incoming: String, atLeast current: String) -> Bool {
    if let lhs = UInt64(incoming), let rhs = UInt64(current) { return lhs >= rhs }
    return incoming == current
  }

  private func resolveEditorReview(
    method: RequestMethod, fileId: String, hunkId: String, baseRevision: String
  ) async throws -> EditorReviewResult {
    try await takeEditorCommand(fileId)
    var owed = editorRefreshTasks[fileId] != nil
    defer { if owed { scheduleEditorReload(fileId) } }
    invalidateEditorRefresh(fileId)
    let answer: JsonValue
    do {
      let params = EditorReviewParams(
        fileId: fileId, hunkId: hunkId, baseRevision: baseRevision,
        idempotencyKey: UUID().uuidString)
      answer = try await sendEditorCommand(method, params, of: fileId)
    } catch {
      if Self.isNotFound(error) {
        // Settled on another device while this one was not connected.
        updateEditor(fileId) {
          $0.review?.hunks.removeAll { $0.hunkId == hunkId }
          guard let review = $0.review, review.hunks.isEmpty else { return }
          ($0.agentCursors[review.paneId], $0.review) = (nil, nil)
        }
      }
      throw error
    }
    let result = try answer.decoded(EditorReviewResult.self)
    upsertEditor(result.file)
    owed = false
    await rereadEditorFile(fileId)
    return result
  }
}
