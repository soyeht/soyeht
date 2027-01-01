import Foundation
import SoyehtProtocol

public struct WritingDocumentView: Sendable {
  public var document: WritingDocument
  public var structure: WritingStructureResult?
  /// The document has more elements, scenes or slides than the engine reads, so no structure
  /// comes. A pane that is drawn from it says so, also under one from before (`footnote`).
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
  /// What a writing pane keys its load on: its document and the connection. The snapshot of a new
  /// connection holds no structure of a writing document (its scenes and slides), so the pane reads
  /// its document again.
  public func writingLoadKey(_ paneId: String) -> String {
    let view = writingDocuments.values.first { $0.document.file.paneId == paneId }
    return "\(view?.loadIdentity ?? paneId):\(connectionRevision)"
  }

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
      replacement[document.file.fileId] = writingView(of: document)
    }
    writingDocuments = replacement
    // What an earlier connection could not read is asked for again.
    for case .writingPane(let paneId) in backgroundLoads.keys {
      backgroundLoads[.writingPane(paneId: paneId)]?.failure = nil
      if live[paneId] == nil { backgroundLoads[.writingPane(paneId: paneId)] = nil }
    }
  }

  /// `document` as the engine gave it. The page stays while it has edits the engine does not, and
  /// so does the structure of that page, without which no screenplay is drawn. This asks about
  /// every such edit, as a snapshot comes before they are sent again; the load of a structure waits
  /// until they are sent, and asks only about refused ones (`holdsRefusedEdits`).
  private func writingView(of document: WritingDocument) -> WritingDocumentView {
    let fileId = document.file.fileId
    return WritingDocumentView(
      document: document,
      structure: hasUnacknowledgedEdits(fileId) ? writingDocuments[fileId]?.structure : nil)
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
      file.keepTextRevision(before: event.revision)
      file.file.revision = event.revision
      editorFiles[event.fileId] = file
      if let viewport = file.viewport, viewport.file.revision != event.revision {
        scheduleEditorReload(event.fileId)
      }
    }
    writingCounts.textChanged(event.fileId)
  }

  func discardWritingPane(_ paneId: String) {
    let fileIds = writingDocuments.values.lazy.filter {
      $0.document.file.paneId == paneId
    }.map(\.document.file.fileId)
    for fileId in fileIds { writingCounts.stop(fileId) }
    backgroundLoads[.writingPane(paneId: paneId)] = nil
    writingDocuments = writingDocuments.filter { $0.value.document.file.paneId != paneId }
  }

  /// The load a writing pane starts itself, when it appears and when its load key changes. A new
  /// connection reads the selected pane as it settles, so that pane does not ask again: a key
  /// pressed between a read and its answer can be redrawn away, and two reads double that time.
  public func loadWritingPaneForItsView(_ paneId: String) async {
    // Only a load that is skipped takes the promise, so the settle knows which pane waits.
    if writingPaneReadByConnection == paneId, selectedPaneId == paneId {
      writingPaneReadByConnection = nil
      return
    }
    await loadShownWritingPane(paneId)
  }

  /// Reads what a pane on screen shows. Nothing here throws, as in `loadEditorPane`: a failure is
  /// the pane's state, and a document that cannot be read never ends the connection that asked.
  /// A pane that has a page keeps it, so the app says the failure instead, but not that the
  /// connection is gone, which it says itself.
  public func loadShownWritingPane(_ paneId: String) async {
    let load = BackgroundLoad.writingPane(paneId: paneId)
    backgroundLoads[load, default: BackgroundLoadRecord()].failure = nil
    await performBackground(load) { [self] in
      do { try await loadWritingPane(paneId) } catch {
        let lost = if case ClientFailure.disconnected = error { true } else { false }
        if !lost, !(error is CancellationError), holdsWritingPage(paneId) { tell(error) }
        throw error
      }
    }.value
  }

  /// What a writing pane has to show: ready once it holds what it draws, failed once the last read
  /// said why it could not, loading while one is on its way. A text is drawn from its page alone,
  /// the others from their structure too.
  public func writingPaneLoad(_ paneId: String) -> EditorPaneLoad {
    let view = writingDocuments.values.first { $0.document.file.paneId == paneId }
    if let view, editorFiles[view.document.file.fileId]?.viewport != nil,
      view.document.kind == .text || view.structure != nil || view.isPastLimits
    {
      return .ready
    }
    if let reason = loadFailure(.writingPane(paneId: paneId)) { return .failed(reason) }
    return .loading
  }

  private func holdsWritingPage(_ paneId: String) -> Bool {
    editorFiles.values.contains { $0.file.paneId == paneId && $0.viewport != nil }
  }

  /// Reads a document again, and throws when it could not: for a step that needs it.
  public func loadWritingPane(_ paneId: String) async throws {
    guard let view = writingDocuments.values.first(where: { $0.document.file.paneId == paneId })
    else { throw ClientFailure.invalidSnapshot }
    let fileId = view.document.file.fileId
    await settleEditorWrites(fileId)
    try await readWritingPage(fileId)
    _ = try await loadWritingStructure(fileId: fileId)
  }

  /// Reads the page the pane has again, where the person left it. Of a document that got shorter
  /// than that it is the last one.
  @discardableResult
  private func readWritingPage(_ fileId: String) async throws -> FileReadResult {
    let start = editorFiles[fileId]?.viewport?.fromLine ?? 0
    let page = try await fullEditorPage(fileId, from: start)
    acceptEditorRead(page, requested: EditorViewportPaging.pageLines)
    if editorFiles[fileId]?.file.revision == page.file.revision {
      invalidateEditorRefresh(fileId)
    }
    return page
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
    let asked = shownWorkspaceId
    let result = try await mutation(
      .writingDocumentCreate,
      WritingDocumentCreateParams(
        workspaceId: workspaceId, section: section, title: title,
        relativeFolder: relativeFolder, idempotencyKey: UUID().uuidString)
    )
    .decoded(WritingDocumentCreateResult.self)
    acceptWritingOpen(
      document: result.document, pane: result.pane, viewport: result.viewport,
      selectPane: selectPane, askedFrom: asked)
    return result
  }

  @discardableResult
  public func openWritingDocument(
    workspaceId: String, path: String, kind: WritingKind, selectPane: Bool = true
  ) async throws -> WritingDocumentOpenResult {
    let asked = shownWorkspaceId
    let result = try await mutation(
      .writingDocumentOpen,
      WritingDocumentOpenParams(
        workspaceId: workspaceId, path: path, kind: kind,
        idempotencyKey: UUID().uuidString)
    )
    .decoded(WritingDocumentOpenResult.self)
    acceptWritingOpen(
      document: result.document, pane: result.pane, viewport: result.viewport,
      selectPane: selectPane, askedFrom: asked)
    return result
  }

  /// Reads what a pane shows besides the text: the count, the elements, the scenes, the slides.
  /// Nil when the document is past what the engine reads, which the pane says in place, and when
  /// its text went on changing, for which it is asked again once it is still. Neither is a failure.
  /// While the engine refuses what was typed it is the kept structure of the page on screen.
  @discardableResult
  public func loadWritingStructure(fileId: String) async throws -> WritingStructureResult? {
    if holdsRefusedEdits(fileId), let kept = writingDocuments[fileId]?.structure { return kept }
    do {
      let result: WritingStructureResult = try await withWritingRevision(fileId) { revision in
        let value = try await self.request(
          .writingStructure, .encoded(WritingStructureParams(fileId: fileId, revision: revision))
        ).decoded(WritingStructureResult.self)
        guard value.document.file.revision == revision else { throw ClientFailure.invalidFrame }
        return value
      }
      acceptWritingStructure(result)
      return result
    } catch {
      guard writingCounts.puts(off: fileId, error) else { throw error }
      return nil
    }
  }

  /// Stores `result` without letting a stale file or sidecar revision overwrite a newer document
  /// or structure.
  func acceptWritingStructure(_ result: WritingStructureResult) {
    let fileId = result.document.file.fileId
    guard let view = writingDocuments[fileId] else { return }
    let existing = view.document
    if let current = UInt64(existing.file.revision),
      let arrived = UInt64(result.document.file.revision), arrived < current
    {
      return
    }
    if existing.file.revision == result.document.file.revision,
      let current = UInt64(existing.sidecarRevision),
      let arrived = UInt64(result.document.sidecarRevision), arrived < current
    {
      if let kept = view.structure,
        kept.document.file.revision == result.document.file.revision,
        let keptSidecar = UInt64(kept.document.sidecarRevision), arrived < keptSidecar
      {
        return
      }
      writingDocuments[fileId] = WritingDocumentView(document: existing, structure: result)
      return
    }
    writingDocuments[fileId] = WritingDocumentView(document: result.document, structure: result)
  }

  /// Formats `range`. Refused when that is all the page the pane has and the document has more:
  /// the lines that are not loaded would be left out without a word. If a newer revision changed
  /// the text at `range`, the format is refused instead of applying to the wrong lines.
  @discardableResult
  public func formatWritingDocument(
    fileId: String, range: SoyehtProtocol.TextRange, kind: WritingFormatKind,
    value: String? = nil, image: WebHostAttachment? = nil, expectedText: String? = nil
  ) async throws -> WritingFormatResult {
    let key = UUID().uuidString
    let unmoved = try unmovedByHistory(fileId)
    let before = editorFiles[fileId]?.file.revision
    let there = {
      self.editorFiles[fileId]?.viewport.flatMap { WritingViewportText.formatTarget(range, of: $0) }
    }
    let collapsed = WritingViewportText.isCollapsed(range)
    let expected = (collapsed && expectedText == "" ? nil : expectedText) ?? there()
    let result: WritingFormatResult = try await withWritingRevision(fileId, changesText: true) {
      asked in
      try unmoved()
      var revision = asked
      if self.editorFiles[fileId]?.textRevision != nil
        || (expected != nil && there() != expected)
      {
        revision = try await self.refreshWritingRevision(fileId)
        if let expected, there() != expected {
          throw ClientFailure.editorCommand(WritingDisplayText.formatTextChanged)
        }
      }
      if let page = self.part(covering: range, in: fileId) {
        throw ClientFailure.editorCommand(WritingDisplayText.formatOfPart(page))
      }
      return try await self.sendEditorCommand(
        .writingFormat,
        WritingFormatParams(
          fileId: fileId, baseRevision: revision, range: range, kind: kind, value: value,
          image: image?.reference, idempotencyKey: key),
        attachments: image.map { [$0] } ?? []
      ).decoded(WritingFormatResult.self)
    }
    await acceptRewrittenWritingFile(result.file, before: before)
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
    updateWritingDocument(result.document)
    return result
  }

  public func requestWritingVariant(
    fileId: String, lineId: String, agentPaneId: String, instruction: String? = nil
  ) async throws -> WritingVariantRequestResult {
    let key = UUID().uuidString
    // `lineId` counts the lines of the structure on screen.
    let shown = writingDocuments[fileId]?.structure?.document.file.revision
    return try await withWritingRevision(fileId) { revision in
      guard revision == shown else {
        throw ClientFailure.editorCommand(WritingDisplayText.takeTextChanged)
      }
      return try await self.mutation(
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
    try await changeWritingVariant(.writingVariantSelect, fileId: fileId) {
      WritingVariantSelectParams(
        fileId: fileId, lineId: lineId, variantId: variantId, baseRevision: $0, idempotencyKey: $1)
    }
  }

  @discardableResult
  public func removeWritingVariant(
    fileId: String, lineId: String, variantId: String
  ) async throws -> WritingVariantResult {
    try await changeWritingVariant(.writingVariantRemove, fileId: fileId) {
      WritingVariantRemoveParams(
        fileId: fileId, lineId: lineId, variantId: variantId, baseRevision: $0, idempotencyKey: $1)
    }
  }

  /// Sends the choice or the removal of a take; `params` gets the revision and the key.
  private func changeWritingVariant<Params: Encodable>(
    _ method: RequestMethod, fileId: String, params: (String, String) -> Params
  ) async throws -> WritingVariantResult {
    let (key, unmoved) = (UUID().uuidString, try unmovedByHistory(fileId))
    let before = editorFiles[fileId]?.file.revision
    let result: WritingVariantResult = try await withWritingRevision(fileId, changesText: true) {
      try unmoved()
      return try await self.sendEditorCommand(method, params($0, key))
        .decoded(WritingVariantResult.self)
    }
    updateWritingDocument(result.document)
    await acceptRewrittenWritingFile(result.document.file, before: before)
    await refreshWritingStructure(result.document.file.fileId)
    return result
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
      try self.refuseWhilePaused(fileId)
      return try await self.mutation(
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
      try self.refuseWhilePaused(fileId)
      return try await self.mutation(
        .writingBeatDelete,
        WritingBeatDeleteParams(
          fileId: fileId, baseRevision: revision, beatId: beatId, idempotencyKey: key)
      ).decoded(WritingBeatResult.self)
    }
    try await acceptWritingBeatResult(result, fileId: fileId)
    return result
  }

  /// A beat is of a text the engine has, which is not the one on screen while typing is paused.
  private func refuseWhilePaused(_ fileId: String) throws {
    guard holdsRefusedEdits(fileId), let text = editorFiles[fileId].flatMap(editorPauseText) else {
      return
    }
    throw ClientFailure.editorCommand(text)
  }

  private func writingRevision(_ fileId: String) throws -> String {
    guard let revision = writingDocuments[fileId]?.document.file.revision else {
      throw ClientFailure.invalidSnapshot
    }
    return revision
  }

  private func refreshWritingPage(_ fileId: String) async {
    do { try await readWritingPage(fileId) } catch {
      settleUnrequested(error, kind: "writing_page_refresh", key: fileId)
      scheduleEditorReload(fileId)
    }
  }

  private func refreshWritingStructure(_ fileId: String) async {
    do { _ = try await loadWritingStructure(fileId: fileId) } catch {
      settleUnrequested(error, kind: "writing_structure_refresh", key: fileId)
    }
  }

  /// The engine wrote the text of `file` in the place of the one of `before`: as after an Undo,
  /// keys wait until the page of it is on screen.
  private func acceptRewrittenWritingFile(_ file: FileDocument, before: String?) async {
    upsertEditor(file)
    if file.revision != before, let wanted = UInt64(file.revision),
      !writingCounts.hasDrawn(.awaitsPage(wanted), of: file.fileId)
    {
      writingHistoryHolds[file.fileId] = .awaitsPage(wanted)
      if editorFiles[file.fileId]?.viewport?.file.revision != file.revision {
        updateEditor(file.fileId) { $0.awaitedPage = .asked }
      }
    }
    await refreshWritingPage(file.fileId)
  }

  /// Runs `operation` on the text the engine has. One that `changesText` needs every edit there
  /// first: the engine refuses an edit that comes after it as one of an older text.
  private func withWritingRevision<Value>(
    _ fileId: String, changesText: Bool = false, operation: (String) async throws -> Value
  ) async throws -> Value {
    if changesText {
      try await takeEditorCommand(fileId)
    } else {
      await settleEditorWrites(fileId)
    }
    do { return try await operation(try writingRevision(fileId)) } catch {
      guard error.isStaleVersion else { throw error }
      return try await operation(try await refreshWritingRevision(fileId))
    }
  }

  private func refreshWritingRevision(_ fileId: String) async throws -> String {
    try await readWritingPage(fileId).file.revision
  }

  private func acceptWritingBeatResult(_ result: WritingBeatResult, fileId: String) async throws {
    guard result.document.file.fileId == fileId else { throw ClientFailure.invalidFrame }
    updateWritingDocument(result.document)
    upsertEditor(result.document.file)
    await refreshWritingStructure(fileId)
  }

  /// Replaces `document` in place so its loaded structure and limit flag survive preference
  /// updates and wait out structure reloads, ignoring an older file or sidecar revision.
  private func updateWritingDocument(_ document: WritingDocument) {
    let fileId = document.file.fileId
    guard let held = writingDocuments[fileId]?.document else {
      writingDocuments[fileId] = writingView(of: document)
      return
    }
    guard !document.predates(held) else { return }
    writingDocuments[fileId]?.document = document
  }

  private func acceptWritingOpen(
    document: WritingDocument, pane: Pane, viewport: FileReadResult, selectPane: Bool,
    askedFrom: String?
  ) {
    guard upsertPane(pane) else { return }
    acceptEditorRead(viewport)
    updateWritingDocument(document)
    if selectPane { selectAnswered(pane.paneId, in: pane.workspaceId, askedFrom: askedFrom) }
  }

  func synchronizeWritingFile(_ file: FileDocument) {
    guard var view = writingDocuments[file.fileId] else { return }
    let changed = view.document.file.revision != file.revision
    view.document.file = file
    writingDocuments[file.fileId] = view
    if changed { writingCounts.textChanged(file.fileId) }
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

  /// Whether the file has local edits the engine has not acknowledged yet.
  public func hasPendingWritingEdits(_ fileId: String) -> Bool {
    hasUnacknowledgedEdits(fileId)
  }

  /// False while `text` still has an edit the engine refused, until the page without it is drawn:
  /// a key would go to a place that is off by that edit. False too for an edit of all the text
  /// while the document has more, at the start of the text while the caret is not on screen
  /// (the text view only draws its own there, and what goes elsewhere, a drop, has its place),
  /// and until what an Undo or a Redo left is on screen.
  func mayType(
    in text: WritingViewportText, over range: NSRange, caret: EditorCaretKeeper,
    of fileId: String
  ) -> Bool {
    guard !holdsKeyForHistory(text, of: fileId) else { return false }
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

  /// The same for a range that names places in the document.
  private func part(
    covering range: SoyehtProtocol.TextRange, in fileId: String
  ) -> FileReadResult? {
    guard let view = editorFiles[fileId], let page = view.viewport, page.isPart,
      let last = page.lines.last
    else { return nil }
    // The lines typed since the page was read are on screen too.
    let typed = Int(view.file.lineCount) - Int(page.file.lineCount)
    let (start, end) = (range.start, range.end)
    let isAll =
      start.line == page.fromLine && start.column == 0 && Int(end.line) == Int(last.line) + typed
      && Int(end.column) >= last.text.utf16.count
    return isAll ? page : nil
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
    writingHistoryAsks[fileId, default: 0] += 1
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
    let hold = changed ? left : earlier
    writingHistoryHolds[fileId] = writingCounts.hasDrawn(hold, of: fileId) ? nil : hold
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

  /// A writing pane drew the page of `revision`: what an Undo or a Redo left is on screen once it
  /// is that page.
  func drewWritingPage(_ fileId: String, revision: UInt64) {
    writingCounts.drew(fileId, revision: revision)
    if case .awaitsPage(let wanted) = writingHistoryHolds[fileId], revision >= wanted {
      writingHistoryHolds[fileId] = nil
    }
  }

  /// A format and a change of take name a place of the text on screen. They are refused while
  /// an Undo or a Redo holds the keys. What this returns refuses them once another was asked,
  /// as before the second try after `stale_version`: their lines may have moved.
  private func unmovedByHistory(_ fileId: String) throws -> @MainActor () throws -> Void {
    let asks = writingHistoryAsks[fileId]
    let unmoved: @MainActor () throws -> Void = {
      guard self.writingHistoryHolds[fileId] != nil || self.writingHistoryAsks[fileId] != asks
      else { return }
      // The command says what a key would be told. A page that did not come is asked for again.
      if self.editorFiles[fileId]?.awaitedPage != nil, self.editorRefreshTasks[fileId] == nil {
        self.scheduleEditorReload(fileId)
      }
      if case .failed(let told) = self.editorFiles[fileId]?.awaitedPage {
        throw ClientFailure.editorCommand(told)
      }
      guard self.connected else { throw ClientFailure.disconnected }
      throw ClientFailure.editorCommand(WritingDisplayText.historyOnItsWay)
    }
    try unmoved()
    return unmoved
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
