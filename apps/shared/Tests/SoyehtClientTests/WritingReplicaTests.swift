import SoyehtProtocol
import Testing

@testable import SoyehtClient

@MainActor @Test func writingSnapshotRequiresOneMatchingLiveOwnedFile() throws {
  let client = EngineClient(socket: "/tmp/writing-replica.sock")
  let pane = writingPane()
  let document = writingDocument()
  try client.applyEditorSnapshot(["files": [try .encoded(document.file)]], panes: [pane])
  try client.applyWritingSnapshot(["writing": [try .encoded(document)]], panes: [pane])

  #expect(client.writingDocuments[document.file.fileId]?.document.file.paneId == pane.paneId)
  #expect(client.editorFiles[document.file.fileId]?.file.path == "Texts/Opening.md")

  var wrong = document
  wrong.kind = .screenplay
  #expect(throws: ClientFailure.self) {
    try client.applyWritingSnapshot(["writing": [try .encoded(wrong)]], panes: [pane])
  }
}

@MainActor @Test func writingEventAppliesOnlyPublishedRevisionsAndClosingDropsTheReplica() throws {
  let client = EngineClient(socket: "/tmp/writing-event.sock")
  let pane = writingPane()
  let document = writingDocument()
  client.upsertPane(pane)
  client.editorFiles[document.file.fileId] = EditorFileView(file: document.file)
  client.writingDocuments[document.file.fileId] = WritingDocumentView(document: document)

  try client.applyWritingEvent(
    .encoded(
      WritingChangedEvent(
        eventId: "1", at: "2026-09-14T12:00:00Z", fileId: document.file.fileId,
        paneId: pane.paneId, revision: "2", sidecarRevision: "4")))

  #expect(client.writingDocuments[document.file.fileId]?.document.file.revision == "2")
  #expect(client.writingDocuments[document.file.fileId]?.document.sidecarRevision == "4")
  #expect(client.editorFiles[document.file.fileId]?.file.revision == "2")

  var wrongPane = pane
  wrongPane.paneId = "another-pane"
  #expect(throws: ClientFailure.self) {
    try client.applyWritingEvent(
      .encoded(
        WritingChangedEvent(
          eventId: "2", at: "2026-09-14T12:00:01Z", fileId: document.file.fileId,
          paneId: wrongPane.paneId, revision: "3", sidecarRevision: "5")))
  }

  client.discardWritingPane(pane.paneId)
  #expect(client.writingDocuments.isEmpty)
}

@MainActor @Test func editorWritesAdvanceTheWritingRevisionWithoutBlankingItsStructure() {
  let client = EngineClient(socket: "/tmp/writing-editor-sync.sock")
  var document = writingDocument()
  client.editorFiles[document.file.fileId] = EditorFileView(file: document.file)
  client.writingDocuments[document.file.fileId] = WritingDocumentView(
    document: document, structure: writingStructure(document))
  let loadIdentity = client.writingDocuments[document.file.fileId]?.loadIdentity

  document.file.revision = "2"
  document.file.dirty = true
  client.upsertEditor(document.file)

  for revision in 3...402 {
    document.file.revision = String(revision)
    client.upsertEditor(document.file)
  }

  #expect(client.writingDocuments[document.file.fileId]?.document.file.revision == "402")
  #expect(client.writingDocuments[document.file.fileId]?.document.file.dirty == true)
  #expect(client.writingDocuments[document.file.fileId]?.structure != nil)
  #expect(client.writingDocuments[document.file.fileId]?.loadIdentity == loadIdentity)
}

@MainActor @Test func preferencesVariantsAndBeatsKeepLoadedStructureAndLimitFlag() async throws {
  let (client, document) = loadedWritingClient(kind: .screenplay)
  let fileId = document.file.fileId
  client.writingDocuments[fileId]?.isPastLimits = true

  var updated = document
  updated.focusMode = true
  client.requestStub = { method, _ in
    switch method {
    case .writingPreferencesSet:
      return try .encoded(WritingPreferencesResult(document: updated))
    case .writingVariantSelect:
      return try .encoded(
        WritingVariantResult(
          document: updated,
          variants: WritingLineVariants(lineId: "l1", line: 0, alternates: [], selectedIndex: 0)))
    case .writingBeatPut:
      return try .encoded(
        WritingBeatResult(
          document: updated,
          beat: BeatCard(
            beatId: "b1", title: "Hook", body: "", category: .story, order: 0, sceneId: nil)))
    case .fileRead:
      return try .encoded(
        FileReadResult(
          file: updated.file, source: .buffer, fromLine: 0, toLine: 1,
          lines: [EditorLine(line: 0, text: "INT. CAFE - DAY", highlights: [])]))
    case .writingStructure:
      throw ClientFailure.remote(ErrorKind.not_found.rawValue, "structure unavailable")
    default:
      throw ClientFailure.invalidFrame
    }
  }

  _ = try await client.setWritingPreferences(fileId: fileId, focusMode: true)
  #expect(client.writingDocuments[fileId]?.document.focusMode == true)
  #expect(client.writingDocuments[fileId]?.structure != nil)
  #expect(client.writingDocuments[fileId]?.isPastLimits == true)
  #expect(client.writingPaneLoad(document.file.paneId) == .ready)

  await #expect(throws: ClientFailure.self) {
    _ = try await client.selectWritingVariant(fileId: fileId, lineId: "l1", variantId: "v2")
  }
  #expect(client.writingDocuments[fileId]?.structure != nil)

  await #expect(throws: ClientFailure.self) {
    _ = try await client.putWritingBeat(
      fileId: fileId, title: "Hook", body: "", category: .story, order: 0)
  }
  #expect(client.writingDocuments[fileId]?.structure != nil)
}

@MainActor private func loadedWritingClient(kind: WritingKind) -> (EngineClient, WritingDocument) {
  let client = EngineClient(socket: "/tmp/writing-keep-structure.sock")
  var document = writingDocument()
  document.kind = kind
  document.section = kind == .screenplay ? .screenplays : .texts
  let page = FileReadResult(
    file: document.file, source: .buffer, fromLine: 0, toLine: 1,
    lines: [EditorLine(line: 0, text: "INT. CAFE - DAY", highlights: [])])
  client.editorFiles[document.file.fileId] = EditorFileView(file: document.file, viewport: page)
  client.writingDocuments[document.file.fileId] = WritingDocumentView(
    document: document, structure: writingStructure(document))
  return (client, document)
}

private func writingPane() -> Pane {
  Pane(
    paneId: "writing-pane", workspaceId: "workspace-1", name: "Opening", cwd: "/repo",
    mode: .writing, state: .idle, source: .protocol, confidence: 1,
    phrase: "writing Opening", generation: 1, cols: 80, rows: 24, record: false,
    writingKind: .text, writingSection: .texts)
}

private func writingDocument() -> WritingDocument {
  WritingDocument(
    file: FileDocument(
      fileId: "file-1", paneId: "writing-pane", workspaceId: "workspace-1",
      path: "Texts/Opening.md", language: .markdown, revision: "1", diskRevision: "1",
      lineCount: 12, byteCount: "240", dirty: false, conflicted: false, watching: true),
    kind: .text, section: .texts, sidecarRevision: "0", font: .reading_serif,
    focusMode: false, fullWidth: false)
}

private func writingStructure(_ document: WritingDocument) -> WritingStructureResult {
  WritingStructureResult(
    document: document, slides: [], scenes: [], elements: [], variants: [], beats: [],
    wordCount: 0, truncated: false)
}
