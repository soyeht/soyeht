import Foundation
import SoyehtProtocol

public struct WritingDocumentView: Sendable {
  public var document: WritingDocument
  public var structure: WritingStructureResult?
  /// The document has more elements, scenes or slides than the engine reads, so no structure
  /// comes and a pane that is drawn from it says so.
  public internal(set) var isPastLimits = false

  public init(document: WritingDocument, structure: WritingStructureResult? = nil) {
    self.document = document
    self.structure = structure
  }

  public var loadIdentity: String {
    "\(document.file.paneId):\(document.file.fileId)"
  }
}

extension EngineClient {
  func applyWritingSnapshot(_ sections: [String: [JsonValue]], panes: [Pane]) throws {
    let live = Dictionary(
      uniqueKeysWithValues: panes.lazy.filter { $0.mode == .writing }.map { ($0.paneId, $0) })
    var replacement: [String: WritingDocumentView] = [:]
    for value in sections["writing"] ?? [] {
      let document = try value.decoded(WritingDocument.self)
      guard let pane = live[document.file.paneId],
        pane.writingKind == document.kind,
        pane.writingSection == document.section,
        editorFiles[document.file.fileId]?.file.paneId == pane.paneId
      else { throw ClientFailure.invalidSnapshot }
      replacement[document.file.fileId] = WritingDocumentView(document: document)
    }
    writingDocuments = replacement
  }

  func applyWritingEvent(_ params: JsonValue) throws {
    let event = try params.decoded(WritingChangedEvent.self)
    guard var view = writingDocuments[event.fileId] else { return }
    guard view.document.file.paneId == event.paneId else {
      throw ClientFailure.invalidFrame
    }
    view.document.file.revision = event.revision
    view.document.sidecarRevision = event.sidecarRevision
    writingDocuments[event.fileId] = view
    if var file = editorFiles[event.fileId] {
      file.file.revision = event.revision
      editorFiles[event.fileId] = file
    }
    scheduleWritingReload(event.fileId)
  }

  func discardWritingPane(_ paneId: String) {
    let fileIds = writingDocuments.values.lazy.filter {
      $0.document.file.paneId == paneId
    }.map(\.document.file.fileId)
    for fileId in fileIds {
      writingRefreshTasks[fileId]?.cancel()
      writingRefreshTasks[fileId] = nil
      writingRefreshGeneration[fileId] = nil
    }
    writingDocuments = writingDocuments.filter { $0.value.document.file.paneId != paneId }
  }

  public func loadWritingPane(_ paneId: String) async throws {
    guard let view = writingDocuments.values.first(where: { $0.document.file.paneId == paneId })
    else { throw ClientFailure.invalidSnapshot }
    await settleEditorWrites(view.document.file.fileId)
    let fileId = view.document.file.fileId
    // The page the pane has, where the person left it.
    let start = editorFiles[fileId]?.viewport?.fromLine ?? 0
    acceptEditorRead(
      try await fullEditorPage(fileId, from: start), requested: EditorViewportPaging.pageLines)
    _ = try await loadWritingStructure(fileId: fileId)
  }

  public func listWritingSection(
    workspaceId: String, section: WritingSection, cursor: String? = nil,
    limit: UInt32 = ClientPolicy.pageSizeWritingSection
  ) async throws -> WritingSectionListResult {
    try await request(
      .writingSectionList,
      .encoded(
        WritingSectionListParams(
          workspaceId: workspaceId, section: section, cursor: cursor,
          limit: min(limit, UInt32(ProtocolLimits.writingSectionEntries))))
    )
    .decoded(WritingSectionListResult.self)
  }

  @discardableResult
  public func createWritingDocument(
    workspaceId: String, section: WritingSection, title: String, relativeFolder: String? = nil,
    selectPane: Bool = true
  ) async throws -> WritingDocumentCreateResult {
    let result = try await mutation(
      .writingDocumentCreate,
      WritingDocumentCreateParams(
        workspaceId: workspaceId, section: section, title: title,
        relativeFolder: relativeFolder, idempotencyKey: UUID().uuidString)
    )
    .decoded(WritingDocumentCreateResult.self)
    acceptWritingOpen(
      document: result.document, pane: result.pane, viewport: result.viewport,
      selectPane: selectPane)
    return result
  }

  @discardableResult
  public func openWritingDocument(
    workspaceId: String, path: String, kind: WritingKind, selectPane: Bool = true
  ) async throws -> WritingDocumentOpenResult {
    let result = try await mutation(
      .writingDocumentOpen,
      WritingDocumentOpenParams(
        workspaceId: workspaceId, path: path, kind: kind,
        idempotencyKey: UUID().uuidString)
    )
    .decoded(WritingDocumentOpenResult.self)
    acceptWritingOpen(
      document: result.document, pane: result.pane, viewport: result.viewport,
      selectPane: selectPane)
    return result
  }

  @discardableResult
  public func loadWritingStructure(fileId: String) async throws -> WritingStructureResult {
    let result: WritingStructureResult
    do {
      result = try await withWritingRevision(fileId) { revision in
        let value = try await self.request(
          .writingStructure, .encoded(WritingStructureParams(fileId: fileId, revision: revision))
        ).decoded(WritingStructureResult.self)
        guard value.document.file.revision == revision else { throw ClientFailure.invalidFrame }
        return value
      }
    } catch {
      if case ClientFailure.remote(ErrorKind.writing_limit_exceeded.rawValue, _, _) = error {
        writingDocuments[fileId]?.isPastLimits = true
      }
      throw error
    }
    writingDocuments[fileId] = WritingDocumentView(document: result.document, structure: result)
    return result
  }

  @discardableResult
  public func formatWritingDocument(
    fileId: String, range: SoyehtProtocol.TextRange, kind: WritingFormatKind,
    value: String? = nil, image: WebHostAttachment? = nil
  ) async throws -> WritingFormatResult {
    let key = UUID().uuidString
    let result: WritingFormatResult = try await withWritingRevision(fileId, changesText: true) {
      revision in
      try await self.mutation(
        .writingFormat,
        WritingFormatParams(
          fileId: fileId, baseRevision: revision, range: range, kind: kind, value: value,
          image: image?.reference, idempotencyKey: key),
        attachments: image.map { [$0] } ?? []
      ).decoded(WritingFormatResult.self)
    }
    acceptWritingFile(result.file)
    _ = try await readEditorFile(
      fileId: result.file.fileId, revision: result.file.revision,
      fromLine: editorFiles[result.file.fileId]?.viewport?.fromLine ?? 0,
      lineCount: UInt32(ProtocolLimits.editorViewportLines))
    return result
  }

  public func readWritingAsset(fileId: String, asset: String) async throws -> Data {
    try await withWritingRevision(fileId) { revision in
      let response = try await self.requestResponse(
        .writingAssetRead,
        .encoded(WritingAssetReadParams(fileId: fileId, revision: revision, asset: asset)))
      let result = try response.value.decoded(WritingAssetReadResult.self)
      guard result.fileId == fileId, result.revision == revision,
        result.image.mimeType == "image/png",
        result.image.name == String(asset.dropFirst("assets/".count)),
        let attachment = response.attachment,
        attachment.reference.attachmentId == result.image.attachmentId,
        attachment.bytes.starts(with: Data([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a])),
        attachment.bytes.count <= ProtocolLimits.writingImageBytes
      else { throw ClientFailure.invalidFrame }
      return attachment.bytes
    }
  }

  @discardableResult
  public func setWritingPreferences(
    fileId: String, font: WritingFont? = nil, focusMode: Bool? = nil,
    fullWidth: Bool? = nil
  ) async throws -> WritingPreferencesResult {
    let key = UUID().uuidString
    let result: WritingPreferencesResult = try await withWritingRevision(fileId) { revision in
      try await self.mutation(
        .writingPreferencesSet,
        WritingPreferencesParams(
          fileId: fileId, baseRevision: revision, font: font, focusMode: focusMode,
          fullWidth: fullWidth, idempotencyKey: key)
      ).decoded(WritingPreferencesResult.self)
    }
    writingDocuments[fileId] = WritingDocumentView(document: result.document)
    return result
  }

  public func requestWritingVariant(
    fileId: String, lineId: String, agentPaneId: String, instruction: String? = nil
  ) async throws -> WritingVariantRequestResult {
    let key = UUID().uuidString
    return try await withWritingRevision(fileId) { revision in
      try await self.mutation(
        .writingVariantRequest,
        WritingVariantRequestParams(
          fileId: fileId, lineId: lineId, baseRevision: revision,
          agentPaneId: agentPaneId, instruction: instruction, idempotencyKey: key)
      ).decoded(WritingVariantRequestResult.self)
    }
  }

  @discardableResult
  public func selectWritingVariant(
    fileId: String, lineId: String, variantId: String
  ) async throws -> WritingVariantResult {
    let key = UUID().uuidString
    let result = try await withWritingRevision(fileId, changesText: true) { revision in
      try await self.mutation(
        .writingVariantSelect,
        WritingVariantSelectParams(
          fileId: fileId, lineId: lineId, variantId: variantId,
          baseRevision: revision, idempotencyKey: key)
      ).decoded(WritingVariantResult.self)
    }
    return try await acceptWritingVariantResult(result)
  }

  @discardableResult
  public func removeWritingVariant(
    fileId: String, lineId: String, variantId: String
  ) async throws -> WritingVariantResult {
    let key = UUID().uuidString
    let result = try await withWritingRevision(fileId, changesText: true) { revision in
      try await self.mutation(
        .writingVariantRemove,
        WritingVariantRemoveParams(
          fileId: fileId, lineId: lineId, variantId: variantId,
          baseRevision: revision, idempotencyKey: key)
      ).decoded(WritingVariantResult.self)
    }
    return try await acceptWritingVariantResult(result)
  }

  public func listWritingBeats(fileId: String) async throws -> WritingBeatListResult {
    let result: WritingBeatListResult = try await withWritingRevision(fileId) { revision in
      try await self.request(
        .writingBeatList, .encoded(WritingBeatListParams(fileId: fileId, revision: revision))
      ).decoded(WritingBeatListResult.self)
    }
    guard result.beats.count <= ProtocolLimits.writingBeatCards else {
      throw ClientFailure.invalidFrame
    }
    return result
  }

  @discardableResult
  public func putWritingBeat(
    fileId: String, beatId: String? = nil, title: String, body: String,
    category: BeatCategory, order: UInt32, sceneId: String? = nil
  ) async throws -> WritingBeatResult {
    let key = UUID().uuidString
    let result: WritingBeatResult = try await withWritingRevision(fileId) { revision in
      try await self.mutation(
        .writingBeatPut,
        WritingBeatPutParams(
          fileId: fileId, baseRevision: revision, beatId: beatId,
          title: title, body: body, category: category, order: order, sceneId: sceneId,
          idempotencyKey: key)
      ).decoded(WritingBeatResult.self)
    }
    try await acceptWritingBeatResult(result, fileId: fileId)
    return result
  }

  @discardableResult
  public func deleteWritingBeat(fileId: String, beatId: String) async throws -> WritingBeatResult {
    let key = UUID().uuidString
    let result: WritingBeatResult = try await withWritingRevision(fileId) { revision in
      try await self.mutation(
        .writingBeatDelete,
        WritingBeatDeleteParams(
          fileId: fileId, baseRevision: revision, beatId: beatId, idempotencyKey: key)
      ).decoded(WritingBeatResult.self)
    }
    try await acceptWritingBeatResult(result, fileId: fileId)
    return result
  }

  private func writingRevision(_ fileId: String) throws -> String {
    guard let revision = writingDocuments[fileId]?.document.file.revision else {
      throw ClientFailure.invalidSnapshot
    }
    return revision
  }

  private func acceptWritingVariantResult(
    _ result: WritingVariantResult
  ) async throws -> WritingVariantResult {
    let fileId = result.document.file.fileId
    writingDocuments[fileId] = WritingDocumentView(document: result.document)
    upsertEditor(result.document.file)
    _ = try await readEditorFile(
      fileId: fileId, revision: result.document.file.revision,
      fromLine: editorFiles[fileId]?.viewport?.fromLine ?? 0,
      lineCount: UInt32(ProtocolLimits.editorViewportLines))
    _ = try await loadWritingStructure(fileId: fileId)
    return result
  }

  /// Runs `operation` on the text the engine has. One that `changesText` needs every edit there
  /// first: the engine refuses an edit that comes after it as one of an older text.
  private func withWritingRevision<Value>(
    _ fileId: String, changesText: Bool = false, operation: (String) async throws -> Value
  ) async throws -> Value {
    if changesText {
      try await settleEditorWritesFully(fileId)
    } else {
      await settleEditorWrites(fileId)
    }
    do { return try await operation(try writingRevision(fileId)) } catch {
      guard case ClientFailure.remote(ErrorKind.stale_version.rawValue, _, _) = error else {
        throw error
      }
      return try await operation(try await refreshWritingRevision(fileId))
    }
  }

  private func refreshWritingRevision(_ fileId: String) async throws -> String {
    let fromLine = editorFiles[fileId]?.viewport?.fromLine ?? 0
    let result = try await readEditorFile(
      fileId: fileId, fromLine: fromLine,
      lineCount: UInt32(ProtocolLimits.editorViewportLines))
    return result.file.revision
  }

  private func acceptWritingBeatResult(_ result: WritingBeatResult, fileId: String) async throws {
    guard result.document.file.fileId == fileId else { throw ClientFailure.invalidFrame }
    writingDocuments[fileId] = WritingDocumentView(document: result.document)
    upsertEditor(result.document.file)
    _ = try await loadWritingStructure(fileId: fileId)
  }

  private func acceptWritingOpen(
    document: WritingDocument, pane: Pane, viewport: FileReadResult, selectPane: Bool
  ) {
    guard upsertPane(pane) else { return }
    acceptEditorRead(viewport)
    writingDocuments[document.file.fileId] = WritingDocumentView(document: document)
    if selectPane { select(pane.paneId) }
  }

  private func acceptWritingFile(_ file: FileDocument) {
    upsertEditor(file)
  }

  func synchronizeWritingFile(_ file: FileDocument) {
    guard var view = writingDocuments[file.fileId] else { return }
    let changed = view.document.file.revision != file.revision
    view.document.file = file
    writingDocuments[file.fileId] = view
    if changed { scheduleWritingReload(file.fileId) }
  }

  private func scheduleWritingReload(_ fileId: String) {
    guard connected, writingDocuments[fileId]?.structure != nil else { return }
    let generation = (writingRefreshGeneration[fileId] ?? 0) &+ 1
    writingRefreshGeneration[fileId] = generation
    writingRefreshTasks[fileId]?.cancel()
    writingRefreshTasks[fileId] = Task { [weak self] in
      do { try await Task.sleep(for: .milliseconds(240)) } catch { return }
      guard let self else { return }
      await self.settleEditorWrites(fileId)
      guard self.writingRefreshGeneration[fileId] == generation else { return }
      do {
        try await self.refreshWritingStructure(fileId, generation: generation)
      } catch is CancellationError {} catch {
        guard self.writingRefreshGeneration[fileId] == generation else { return }
        self.settleUnrequested(error, kind: "writing_reload", key: fileId)
      }
      if self.writingRefreshGeneration[fileId] == generation {
        self.writingRefreshTasks[fileId] = nil
      }
    }
  }

  private func refreshWritingStructure(_ fileId: String, generation: UInt64) async throws {
    let revision = try writingRevision(fileId)
    let result = try await request(
      .writingStructure, .encoded(WritingStructureParams(fileId: fileId, revision: revision))
    ).decoded(WritingStructureResult.self)
    guard result.document.file.revision == revision,
      writingRefreshGeneration[fileId] == generation,
      writingDocuments[fileId]?.document.file.revision == revision
    else { return }
    writingDocuments[fileId] = WritingDocumentView(document: result.document, structure: result)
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

  // MARK: The ends of the document (`WritingEndCommand`)

  /// Does `command` when the page on screen does not reach that end of the document, and says
  /// whether it did: the page of that end is read and the caret lands there
  /// (`WritingViewportText.take`). A selection cannot go past the page, so the person is told.
  /// False when the text view does the command itself.
  public func does(_ command: WritingEndCommand, in fileId: String) -> Bool {
    guard let page = editorFiles[fileId]?.viewport, !command.end.isHeld(by: page) else {
      return false
    }
    if command.extendsSelection {
      tell(ClientFailure.editorCommand(WritingDisplayText.selectionPastPart(page)))
    } else {
      perform { try await command.end.reach(fileId, in: self, extending: nil) }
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

  // MARK: Undo and Redo, the engine's history of the file (contract 09, item 9f)

  /// Undoes or redoes in the file of a writing pane, as `replayEditorHistory` does, and tells the
  /// person when it cannot. The caret then lands where the change was (`WritingViewportText.take`).
  /// `nothingToReplay` runs when the engine's history has no such step. Nil when nothing was
  /// asked: an Undo or a Redo is on its way, the pane waits for a page, or there is no
  /// connection.
  @discardableResult
  public func replayWritingHistory(
    _ fileId: String, _ direction: EditorHistoryDirection,
    nothingToReplay: (@MainActor () -> Void)? = nil
  ) -> Task<Void, Never>? {
    guard writingHistoryHolds[fileId] != .asked, editorFiles[fileId] != nil else { return nil }
    // The text on screen is not the engine's: Undo is answered as a key is.
    guard editorFiles[fileId]?.awaitedPage == nil else {
      answerRefusedKey(fileId)
      return nil
    }
    // A request would wait for a connection, and change the text when nobody expects it.
    guard connected else {
      tell(ClientFailure.disconnected)
      return nil
    }
    let earlier = writingHistoryHolds[fileId]
    writingHistoryHolds[fileId] = .asked
    // Counted at the key: the engine may refuse what was typed before the task runs.
    let discards = editorFiles[fileId]?.textDiscards
    return Task {
      let applied = await replayHeldWritingHistory(
        fileId, direction, after: earlier, discards: discards)
      if applied == false { nothingToReplay?() }
    }
  }

  /// Whether the engine changed the text; nil when it was not asked or did not say. `earlier` is
  /// what an Undo before this one still waits for, which stays when this one changes nothing.
  private func replayHeldWritingHistory(
    _ fileId: String, _ direction: EditorHistoryDirection, after earlier: WritingHistoryHold?,
    discards: Int?
  ) async -> Bool? {
    sendAgainWhatWasUnanswered(fileId)
    await settleEditorWrites(fileId)
    // The engine refused what was typed while it was on its way, and the person was told. An
    // Undo now would take back the words before it, which are still on screen.
    guard editorFiles[fileId]?.textDiscards == discards else {
      writingHistoryHolds[fileId] = earlier
      return nil
    }
    let before = editorFiles[fileId]?.file.revision
    var applied: Bool?
    var failure: (any Error)?
    do {
      applied = try await replayEditorHistory(fileId, direction: direction).applied
    } catch {
      failure = error
    }
    let view = editorFiles[fileId]
    let changed = view?.file.revision != before
    let left = view.flatMap { UInt64($0.file.revision) }.map(WritingHistoryHold.awaitsPage)
    writingHistoryHolds[fileId] = changed ? left : earlier
    let behind = view?.viewport?.file.revision != view?.file.revision
    if changed, behind {
      // Typing waits for the page of what the engine changed, and a key is answered as after an
      // edit it refused.
      updateEditor(fileId) { $0.awaitedPage = .asked }
      if let failure { _ = pauseWithoutPage(fileId, failure) }
    } else if let failure {
      tell(failure)
    }
    // The request put off the reload that the last key was owed, or the new page did not come.
    if behind { scheduleEditorReload(fileId) }
    return applied
  }

  /// Whether a key of a writing pane that shows `text` is not taken: an Undo or a Redo is on its
  /// way, or what it left is not on screen yet.
  func holdsKeyForHistory(_ text: WritingViewportText, of fileId: String) -> Bool {
    guard let hold = writingHistoryHolds[fileId] else { return false }
    if case .awaitsPage(let revision) = hold {
      if text.revision >= revision {
        writingHistoryHolds[fileId] = nil
        return false
      }
      // Nothing is said while the page is on its way; once its read failed, every key is.
      answerRefusedKey(fileId)
    } else if !connected {
      tell(ClientFailure.disconnected)
    }
    return true
  }
}
