import SoyehtProtocol
import Testing

@testable import SoyehtClient

@MainActor @Test func editorSnapshotReplacesOnlyFilesBoundToLiveEditorPanes() throws {
  let client = EngineClient(socket: "/tmp/editor-replica.sock")
  let pane = editorPane()
  let file = editorFile()
  try client.applyEditorSnapshot(
    ["files": [try .encoded(file)]], panes: [pane])
  client.select(pane.paneId)

  #expect(client.editorFiles.count == 1)
  #expect(client.selectedEditorFile?.file.fileId == file.fileId)
  client.editorNavigationTarget = EditorNavigationTarget(
    id: "target-1", fileId: file.fileId, position: TextPosition(line: 2, column: 3))

  var orphan = file
  orphan.paneId = "missing-pane"
  #expect(throws: ClientFailure.self) {
    try client.applyEditorSnapshot(["files": [try .encoded(orphan)]], panes: [pane])
  }

  try client.applyEditorSnapshot(["files": []], panes: [pane])
  #expect(client.editorFiles.isEmpty)
  #expect(client.editorNavigationTarget == nil)
}

@MainActor @Test func editorEventsUpdateOnlyEnginePublishedFacts() throws {
  let client = EngineClient(socket: "/tmp/editor-events.sock")
  let file = editorFile()
  client.editorFiles[file.fileId] = EditorFileView(file: file)
  let author = FileAuthor(
    actor: Actor(role: .agent, client: "fixture", paneId: "agent-1"), name: "Worker")

  try client.applyEditorEvent(
    .fileChangedOnDisk,
    .encoded(
      FileChangedOnDiskEvent(
        eventId: "1", at: "2026-09-12T20:00:00Z", fileId: file.fileId,
        diskRevision: "2", changedLines: [3, 4])))
  #expect(client.editorFiles[file.fileId]?.file.diskRevision == "2")
  #expect(client.editorFiles[file.fileId]?.changedLines == [3, 4])

  var saved = file
  saved.revision = "2"
  saved.diskRevision = "2"
  try client.applyEditorEvent(
    .fileSaved,
    .encoded(
      FileSavedEvent(
        eventId: "2", at: "2026-09-12T20:00:01Z", file: saved, by: author)))
  #expect(client.editorFiles[file.fileId]?.file.revision == "2")
  #expect(client.editorFiles[file.fileId]?.lastSavedBy?.name == "Worker")
  #expect(client.editorFiles[file.fileId]?.changedLines.isEmpty == true)

  try client.applyEditorEvent(
    .fileConflict,
    .encoded(
      FileConflictEvent(
        eventId: "3", at: "2026-09-12T20:00:02Z", fileId: file.fileId,
        baseRevision: "1", draftRevision: "2", diskRevision: "3")))
  #expect(client.editorFiles[file.fileId]?.conflict?.diskRevision == "3")
  #expect(client.editorFiles[file.fileId]?.file.conflicted == true)
  #expect(client.editorFiles[file.fileId]?.file.revision == "2")

  let diagnostic = FileDiagnostic(
    diagnosticId: "diagnostic-1", range: textRange(), severity: .warning,
    message: "Check this value", source: "fixture")
  try client.applyEditorEvent(
    .lspDiagnostics,
    .encoded(
      LspDiagnosticsEvent(
        eventId: "4", at: "2026-09-12T20:00:03Z", fileId: file.fileId,
        revision: "2", items: [diagnostic])))
  #expect(client.editorFiles[file.fileId]?.diagnostics.first?.diagnosticId == "diagnostic-1")
  #expect(client.editorFiles[file.fileId]?.diagnosticRevision == "2")

  let stale = FileDiagnostic(
    diagnosticId: "stale", range: textRange(), severity: .error,
    message: "Old position", source: "fixture")
  try client.applyEditorEvent(
    .lspDiagnostics,
    .encoded(
      LspDiagnosticsEvent(
        eventId: "5", at: "2026-09-12T20:00:04Z", fileId: file.fileId,
        revision: "1", items: [stale])))
  #expect(client.editorFiles[file.fileId]?.diagnostics.first?.diagnosticId == "diagnostic-1")

  saved.revision = "3"
  try client.applyEditorEvent(
    .fileSaved,
    .encoded(
      FileSavedEvent(
        eventId: "6", at: "2026-09-12T20:00:05Z", file: saved, by: author)))
  #expect(client.editorFiles[file.fileId]?.diagnostics.isEmpty == true)
  #expect(client.editorFiles[file.fileId]?.diagnosticRevision == nil)

  try client.applyEditorEvent(
    .editorAgentCursor,
    .encoded(
      EditorAgentCursorEvent(
        eventId: "7", at: "2026-09-12T20:00:06Z", fileId: file.fileId,
        paneId: "agent-1", name: "Worker", position: TextPosition(line: 4, column: 2))))
  #expect(client.editorFiles[file.fileId]?.agentCursors["agent-1"]?.position.line == 4)

  try client.applyEditorEvent(
    .editorReviewRequested,
    .encoded(
      EditorReviewRequestedEvent(
        eventId: "8", at: "2026-09-12T20:00:07Z", fileId: file.fileId,
        revision: "2", paneId: "agent-1", hunks: [])))
  #expect(client.editorFiles[file.fileId]?.review == nil)

  let hunk = DiffHunk(
    hunkId: "agent-change", oldStart: 0, oldLines: 1, newStart: 0, newLines: 1,
    lines: [DiffLine(kind: .added, newLine: 0, text: "let value = 2", author: author)])
  try client.applyEditorEvent(
    .editorReviewRequested,
    .encoded(
      EditorReviewRequestedEvent(
        eventId: "9", at: "2026-09-12T20:00:08Z", fileId: file.fileId,
        revision: "2", paneId: "agent-1", hunks: [hunk])))
  #expect(client.editorFiles[file.fileId]?.review == nil)

  saved.revision = "3"
  client.editorFiles[file.fileId] = EditorFileView(file: saved)
  try client.applyEditorEvent(
    .editorReviewRequested,
    .encoded(
      EditorReviewRequestedEvent(
        eventId: "10", at: "2026-09-12T20:00:09Z", fileId: file.fileId,
        revision: "3", paneId: "agent-1", hunks: [hunk])))
  #expect(client.editorFiles[file.fileId]?.review?.hunks.first?.hunkId == "agent-change")

  var next = saved
  next.revision = "4"
  try client.applyEditorEvent(
    .fileSaved,
    .encoded(
      FileSavedEvent(
        eventId: "11", at: "2026-09-12T20:00:10Z", file: next, by: author)))
  #expect(client.editorFiles[file.fileId]?.review == nil)

  client.discardEditorPane(file.paneId)
  #expect(client.editorFiles.isEmpty)
}

@MainActor @Test func closingAnEditorPaneClearsItsNavigationTarget() {
  let client = EngineClient(socket: "/tmp/editor-navigation.sock")
  let file = editorFile()
  client.editorFiles[file.fileId] = EditorFileView(file: file)
  client.editorNavigationTarget = EditorNavigationTarget(
    id: "target-2", fileId: file.fileId, position: TextPosition(line: 3, column: 1))

  client.discardEditorPane(file.paneId)

  #expect(client.editorFiles.isEmpty)
  #expect(client.editorNavigationTarget == nil)
}

/// An open file at revision 9 with the parts "first" and "second" of an agent's change.
@MainActor private func engineWithTwoPartsToReview() async throws -> FakeFileEngine {
  let engine = FakeFileEngine(lines: ["one", "two"])
  engine.revision = 9
  try await engine.open()
  try engine.review(["first", "second"], at: 9)
  return engine
}

/// The place where the agent is editing goes with the last part of its review.
@MainActor @Test func theAgentsPlaceLeavesWithItsReview() async throws {
  let engine = try await engineWithTwoPartsToReview()
  let paneId = try #require(engine.view?.review?.paneId)
  try engine.client.applyEditorEvent(
    .editorAgentCursor,
    .encoded(
      EditorAgentCursorEvent(
        eventId: "cursor", at: "2026-09-12T20:00:08Z", fileId: "file-1", paneId: paneId,
        name: "Worker", position: TextPosition(line: 0, column: 1))))
  try engine.review(["second"], at: 9)
  #expect(engine.view?.agentCursors[paneId] != nil)
  try engine.review([], at: 9)
  #expect(engine.view?.review == nil)
  #expect(engine.view?.agentCursors[paneId] == nil)
}

/// The engine tells of the parts that are left before it answers the rejection.
@MainActor @Test func rejectingOnePartOfAnAgentsChangeKeepsTheOthers() async throws {
  let engine = try await engineWithTwoPartsToReview()
  let answer = try #require(engine.client.requestStub)
  engine.client.requestStub = { method, params in
    guard method == .editorReviewReject else { return try await answer(method, params) }
    engine.revision = 10
    try engine.review(["second"], at: 10)
    return try .encoded(EditorReviewResult(file: engine.document, hunkId: "first"))
  }

  _ = try await engine.client.rejectEditorReview(
    fileId: "file-1", hunkId: "first", baseRevision: "9")
  #expect(engine.view?.file.revision == "10")
  #expect(engine.reviewed == ["second"])

  try engine.review(["first"], at: 9)
  #expect(engine.reviewed == ["second"])
}

@MainActor @Test func rejectingWhileAReloadIsInFlightKeepsRemainingReviewHunks() async throws {
  let engine = try await engineWithTwoPartsToReview()
  let base = try #require(engine.client.requestStub)
  let staleFile = engine.document
  var holdNextRead = true
  var releaseRead: CheckedContinuation<JsonValue, any Error>?
  var readStarted: CheckedContinuation<Void, Never>?
  engine.client.requestStub = { method, params in
    if method == .fileRead, holdNextRead {
      holdNextRead = false
      readStarted?.resume()
      readStarted = nil
      return try await withCheckedThrowingContinuation { releaseRead = $0 }
    }
    if method == .editorReviewReject {
      engine.revision = 10
      try engine.review(["second"], at: 10)
      let stalePage = FileReadResult(
        file: staleFile, source: .buffer, fromLine: 0, toLine: 2,
        lines: [
          EditorLine(line: 0, text: "one", highlights: []),
          EditorLine(line: 1, text: "two", highlights: []),
        ])
      releaseRead?.resume(returning: try .encoded(stalePage))
      return try .encoded(EditorReviewResult(file: engine.document, hunkId: "first"))
    }
    return try await base(method, params)
  }

  let reload = Task { try await engine.client.refreshEditorFile("file-1") }
  if holdNextRead { await withCheckedContinuation { readStarted = $0 } }
  _ = try await engine.client.rejectEditorReview(
    fileId: "file-1", hunkId: "first", baseRevision: "9")
  try await reload.value

  #expect(engine.view?.file.revision == "10")
  #expect(engine.reviewed == ["second"])
  engine.client.upsertEditor(staleFile)
  #expect(engine.reviewed == ["second"])
}

@MainActor @Test func aPartSettledOnAnotherDeviceLeavesTheScreenWhenItIsAnswered() async throws {
  let engine = FakeFileEngine(lines: ["one", "two"])
  try await engine.open()
  try engine.review(["first", "second"], at: 1)
  let answer = try #require(engine.client.requestStub)
  engine.client.requestStub = { method, params in
    guard method == .editorReviewAccept else { return try await answer(method, params) }
    throw ClientFailure.remote(ErrorKind.not_found.rawValue, "Agent review not found")
  }

  for left in [["second"], nil] {
    await #expect(throws: ClientFailure.self) {
      _ = try await engine.client.acceptEditorReview(
        fileId: "file-1", hunkId: left == nil ? "second" : "first", baseRevision: "1")
    }
    #expect(engine.reviewed == left)
  }
}

@MainActor @Test func undoUsesShownRevisionAndReloadsWhenEngineRefusesAsStale() async throws {
  let engine = FakeFileEngine(lines: ["one"])
  try await engine.open()
  engine.lines = ["one", "two"]
  engine.revision = 2
  engine.client.upsertEditor(engine.document)
  #expect(engine.view?.textRevision == "1")

  let base = try #require(engine.client.requestStub)
  var sentBaseRevision: String?
  engine.client.requestStub = { method, params in
    guard method == .fileUndo else { return try await base(method, params) }
    let undo = try params.decoded(FileUndoParams.self)
    sentBaseRevision = undo.baseRevision
    guard undo.baseRevision == "\(engine.revision)" else {
      throw ClientFailure.remote(ErrorKind.stale_version.rawValue, "stale")
    }
    return try await base(method, params)
  }

  await #expect(throws: ClientFailure.self) {
    try await engine.client.replayEditorHistory("file-1", direction: .undo)
  }
  #expect(sentBaseRevision == "1")
  #expect(engine.view?.textRevision == "1", "a key that waited is for the text on screen")
  await engine.client.editorRefreshTasks["file-1"]?.value
  #expect(engine.client.problem == nil)
  #expect(engine.view?.viewport?.lines.map(\.text) == ["one", "two"])
  #expect(engine.view?.textRevision == nil)
}

@MainActor @Test func revertAndFormatSendShownTextRevisionInsteadOfUnseenEngineRevision()
  async throws
{
  let engine = FakeFileEngine(lines: ["one"])
  try await engine.open()
  engine.revision = 6
  engine.client.upsertEditor(engine.document)
  #expect(engine.view?.textRevision == "1")

  let base = try #require(engine.client.requestStub)
  var sent: [RequestMethod: String] = [:]
  engine.client.requestStub = { method, params in
    switch method {
    case .fileRevert:
      sent[method] = try params.decoded(FileRevertParams.self).baseRevision
      throw ClientFailure.remote(ErrorKind.stale_version.rawValue, "stale")
    case .fileFormat:
      sent[method] = try params.decoded(FileFormatParams.self).baseRevision
      throw ClientFailure.remote(ErrorKind.stale_version.rawValue, "stale")
    default: return try await base(method, params)
    }
  }

  await #expect(throws: ClientFailure.self) {
    try await engine.client.revertEditorFile("file-1", versionId: "v1")
  }
  await #expect(throws: ClientFailure.self) {
    try await engine.client.formatEditorFile("file-1")
  }
  #expect(sent[.fileRevert] == "1")
  #expect(sent[.fileFormat] == "1")
}

@MainActor @Test func undoSchedulesReloadWhenPageReadFailsAfterApply() async throws {
  let engine = FakeFileEngine(lines: ["one"])
  try await engine.open()
  let base = try #require(engine.client.requestStub)
  engine.client.requestStub = { method, params in
    if method == .fileUndo {
      engine.revision = 2
      return try .encoded(
        FileUndoResult(
          file: engine.document, applied: true, changedLines: [0],
          cursor: TextPosition(line: 0, column: 0)))
    }
    if method == .fileRead {
      throw ClientFailure.remote(ErrorKind.internal_error.rawValue, "read failed")
    }
    return try await base(method, params)
  }

  await #expect(throws: ClientFailure.self) {
    _ = try await engine.client.replayEditorHistory("file-1", direction: .undo)
  }
  #expect(engine.client.editorRefreshTasks["file-1"] != nil)
  engine.client.invalidateEditorRefresh("file-1")
}

private func editorPane() -> Pane {
  Pane(
    paneId: "editor-pane", workspaceId: "workspace-1", name: "main.swift", cwd: "/repo",
    mode: .editor, state: .idle, source: .protocol, confidence: 1, phrase: "editing main.swift",
    generation: 1, cols: 80, rows: 24, record: false)
}

private func editorFile() -> FileDocument {
  FileDocument(
    fileId: "file-1", paneId: "editor-pane", workspaceId: "workspace-1",
    path: "Sources/main.swift", language: .swift, revision: "1", diskRevision: "1",
    lineCount: 8, byteCount: "120", dirty: false, conflicted: false, watching: true)
}

private func textRange() -> TextRange {
  TextRange(
    start: TextPosition(line: 3, column: 1), end: TextPosition(line: 3, column: 5))
}

@MainActor @Test func editorAndWritingMutationsSucceedWhenFollowUpRefreshFails() async throws {
  let engine = FakeFileEngine(lines: ["one", "two"])
  try await engine.open()
  let client = engine.client
  let base = try #require(client.requestStub)
  var failReads = false
  func writingDoc() -> WritingDocument {
    WritingDocument(
      file: engine.document, kind: .text, section: .texts, sidecarRevision: "1",
      font: .reading_serif, focusMode: false, fullWidth: false)
  }
  client.writingDocuments["file-1"] = WritingDocumentView(document: writingDoc())
  client.requestStub = { method, params in
    if method == .fileRead, failReads {
      throw ClientFailure.requestTimeout(method.rawValue)
    }
    switch method {
    case .fileWrite:
      failReads = true
      engine.revision += 1
      return try .encoded(FileWriteResult(file: engine.document, changedLines: [0]))
    case .fileRevert:
      engine.revision += 1
      return try .encoded(FileRevertResult(file: engine.document))
    case .fileFormat:
      engine.revision += 1
      return try .encoded(FileFormatResult(file: engine.document))
    case .editorReviewAccept:
      engine.revision += 1
      return try .encoded(EditorReviewResult(file: engine.document, hunkId: "h1"))
    case .writingFormat:
      engine.revision += 1
      return try .encoded(WritingFormatResult(file: engine.document))
    case .writingVariantSelect:
      engine.revision += 1
      return try .encoded(
        WritingVariantResult(
          document: writingDoc(),
          variants: WritingLineVariants(lineId: "l1", line: 0, alternates: [], selectedIndex: 0)))
    case .writingBeatPut:
      engine.revision += 1
      return try .encoded(
        WritingBeatResult(
          document: writingDoc(),
          beat: BeatCard(
            beatId: "b1", title: "Beat", body: "", category: .story, order: 0, sceneId: nil)))
    case .writingStructure:
      throw ClientFailure.requestTimeout(method.rawValue)
    default: return try await base(method, params)
    }
  }

  let sub = try await client.substituteEditorFile(
    fileId: "file-1", pattern: "one", replacement: "ONE", everyMatch: true)
  #expect(sub?.file.revision == "2")
  let rev = try await client.revertEditorFile("file-1", versionId: "v1")
  #expect(rev.file.revision == "3")
  let fmt = try await client.formatEditorFile("file-1")
  #expect(fmt.file.revision == "4")
  let acc = try await client.acceptEditorReview(
    fileId: "file-1", hunkId: "h1", baseRevision: "4")
  #expect(acc.file.revision == "5")

  client.editorFiles["file-1"]?.textRevision = nil
  let line0 = TextRange(
    start: TextPosition(line: 0, column: 0), end: TextPosition(line: 0, column: 3))
  let wFmt = try await client.formatWritingDocument(fileId: "file-1", range: line0, kind: .bold)
  #expect(wFmt.file.revision == "6")
  let wVar = try await client.selectWritingVariant(fileId: "file-1", lineId: "l1", variantId: "v1")
  #expect(wVar.document.file.revision == "7")
  let wBeat = try await client.putWritingBeat(
    fileId: "file-1", title: "Beat", body: "", category: .story, order: 0)
  #expect(wBeat.document.file.revision == "8")
  client.invalidateEditorRefresh("file-1")
}
