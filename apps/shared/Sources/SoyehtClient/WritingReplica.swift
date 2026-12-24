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
    scheduleWritingCount(event.fileId)
  }

  func discardWritingPane(_ paneId: String) {
    let fileIds = writingDocuments.values.lazy.filter {
      $0.document.file.paneId == paneId
    }.map(\.document.file.fileId)
    for fileId in fileIds { stopWritingCount(fileId) }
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

  /// Reads what a pane shows besides the text: the count, the elements, the scenes, the slides.
  /// Nil when the document is past what the engine reads, which the pane says in place, and when
  /// its text went on changing, for which it is asked again once it is still. Neither is a failure.
  @discardableResult
  public func loadWritingStructure(fileId: String) async throws -> WritingStructureResult? {
    do {
      let result: WritingStructureResult = try await withWritingRevision(fileId) { revision in
        let value = try await self.request(
          .writingStructure, .encoded(WritingStructureParams(fileId: fileId, revision: revision))
        ).decoded(WritingStructureResult.self)
        guard value.document.file.revision == revision else { throw ClientFailure.invalidFrame }
        return value
      }
      writingDocuments[fileId] = WritingDocumentView(document: result.document, structure: result)
      return result
    } catch {
      guard isWritingCountPutOff(fileId, error) else { throw error }
      writingCounts[fileId] = writingCounts[fileId] ?? WritingCount()
      // One that is past its limits is counted again when its text changes.
      if writingDocuments[fileId]?.isPastLimits != true { scheduleWritingCount(fileId) }
      return nil
    }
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
    let result: WritingVariantResult = try await withWritingRevision(fileId, changesText: true) {
      revision in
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
    let result: WritingVariantResult = try await withWritingRevision(fileId, changesText: true) {
      revision in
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
    if changed { scheduleWritingCount(file.fileId) }
  }
}
