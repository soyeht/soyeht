import Foundation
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
  client.connected = true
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

  _ = try await client.selectWritingVariant(fileId: fileId, lineId: "l1", variantId: "v2")
  #expect(client.writingDocuments[fileId]?.structure != nil)

  _ = try await client.putWritingBeat(
    fileId: fileId, title: "Hook", body: "", category: .story, order: 0)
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

@Test func lineSpanCoversOnlyTheLinesTouchedByAnEdit() {
  let text = WritingViewportText(source: "INT. CAFE\nMARA\nHello there.")
  #expect(
    text.lineSpan(covering: NSRange(location: 12, length: 0)) == NSRange(location: 10, length: 4))
  #expect(
    text.lineSpan(covering: NSRange(location: 8, length: 4)) == NSRange(location: 0, length: 14))
  let empty = WritingViewportText(source: "")
  #expect(
    empty.lineSpan(covering: NSRange(location: 0, length: 0)) == NSRange(location: 0, length: 0))
}

@Test func slideSelectionStaysOnChosenSlideOrNearestIndexAndPlayerClamps() {
  let five: [WritingSlide] = (0..<UInt32(5)).map { idx in
    let start = idx * 2
    return WritingSlide(
      index: idx, startLine: start, endLine: start + 1,
      heading: "Slide \(idx + 1)", notes: "", imagePaths: [])
  }
  var six = five
  six.append(
    WritingSlide(
      index: 5, startLine: 10, endLine: 11, heading: "Slide 6", notes: "", imagePaths: []))
  #expect(WritingSlideSelection.reconciled(2, in: five) == 2)
  #expect(WritingSlideSelection.reconciled(2, in: six) == 2)
  #expect(WritingSlideSelection.reconciled(2, in: Array(five.prefix(2))) == 1)
  #expect(WritingSlideSelection.reconciled(2, in: []) == 0)

  var show = WritingSlideShowState(index: 4, slideCount: 5)
  let empty = show.reconcile(slideCount: 3)
  #expect(!empty)
  #expect(show.index == 2)
}

@MainActor @Test func staleSidecarRevisionNeverReplacesNewerDocument() async throws {
  let (client, original) = loadedWritingClient(kind: .text)
  let fileId = original.file.fileId
  var newer = original
  newer.sidecarRevision = "3"
  newer.font = .sans
  newer.focusMode = true
  newer.fullWidth = true
  client.writingDocuments[fileId]?.document = newer

  var olderSidecar = original
  olderSidecar.sidecarRevision = "1"
  olderSidecar.font = .reading_serif
  olderSidecar.focusMode = false
  olderSidecar.fullWidth = false
  var structure = writingStructure(olderSidecar)
  structure.wordCount = 42

  client.acceptWritingStructure(structure)

  let kept = try #require(client.writingDocuments[fileId])
  #expect(kept.document.sidecarRevision == "3")
  #expect(kept.document.font == .sans)
  #expect(kept.document.focusMode == true)
  #expect(kept.document.fullWidth == true)
  #expect(kept.structure?.wordCount == 42)

  var newerStructure = writingStructure(newer)
  newerStructure.wordCount = 99
  client.acceptWritingStructure(newerStructure)
  client.acceptWritingStructure(structure)
  let afterStale = try #require(client.writingDocuments[fileId])
  #expect(afterStale.structure?.document.sidecarRevision == "3")
  #expect(afterStale.structure?.wordCount == 99)

  client.writingDocuments[fileId] = WritingDocumentView(document: newer, structure: nil)
  client.acceptWritingStructure(structure)
  let whenEmpty = try #require(client.writingDocuments[fileId])
  #expect(whenEmpty.document.sidecarRevision == "3")
  #expect(whenEmpty.structure?.wordCount == 42)

  var gate: CheckedContinuation<JsonValue, Error>?
  client.requestStub = { method, _ in
    guard method == .writingStructure else { throw ClientFailure.invalidFrame }
    return try await withCheckedThrowingContinuation { gate = $0 }
  }
  let inFlight = Task { try await client.loadWritingStructure(fileId: fileId) }
  while gate == nil { await Task.yield() }
  client.discardWritingPane(original.file.paneId)
  gate?.resume(returning: try .encoded(newerStructure))
  _ = try await inFlight.value
  #expect(client.writingDocuments[fileId] == nil)
}

@MainActor @Test func stalePreferenceReplyNeverRevertsNewerFileOrSidecarRevision() async throws {
  let (client, original) = loadedWritingClient(kind: .text)
  let fileId = original.file.fileId
  var gate: CheckedContinuation<JsonValue, Error>?
  client.requestStub = { method, _ in
    guard method == .writingPreferencesSet else { throw ClientFailure.invalidFrame }
    return try await withCheckedThrowingContinuation { gate = $0 }
  }

  let prefTask = Task { try await client.setWritingPreferences(fileId: fileId, font: .sans) }
  while gate == nil { await Task.yield() }

  var newerSidecar = original
  newerSidecar.sidecarRevision = "2"
  newerSidecar.focusMode = true
  client.acceptWritingStructure(writingStructure(newerSidecar))

  var staleSidecar = original
  staleSidecar.sidecarRevision = "1"
  staleSidecar.font = .sans
  staleSidecar.focusMode = false
  gate?.resume(returning: try .encoded(WritingPreferencesResult(document: staleSidecar)))
  _ = try await prefTask.value

  let afterSidecar = try #require(client.writingDocuments[fileId]?.document)
  #expect(afterSidecar.sidecarRevision == "2")
  #expect(afterSidecar.focusMode == true)

  gate = nil
  let secondTask = Task { try await client.setWritingPreferences(fileId: fileId, fullWidth: true) }
  while gate == nil { await Task.yield() }

  try client.applyWritingEvent(
    .encoded(
      WritingChangedEvent(
        eventId: "ev-rev", at: "", fileId: fileId, paneId: original.file.paneId,
        revision: "2", sidecarRevision: "3")))

  var staleFile = original
  staleFile.file.revision = "1"
  staleFile.sidecarRevision = "4"
  staleFile.fullWidth = true
  gate?.resume(returning: try .encoded(WritingPreferencesResult(document: staleFile)))
  _ = try await secondTask.value

  let afterFile = try #require(client.writingDocuments[fileId]?.document)
  #expect(afterFile.file.revision == "2")
  #expect(afterFile.sidecarRevision == "3")
  #expect(afterFile.fullWidth == false)

  gate = nil
  let conflictTask = Task {
    try await client.setWritingPreferences(fileId: fileId, focusMode: false)
  }
  while gate == nil { await Task.yield() }

  var conflicted = try #require(client.writingDocuments[fileId]?.document)
  conflicted.file.diskRevision = "2"
  conflicted.file.conflicted = true
  client.writingDocuments[fileId]?.document = conflicted

  var preConflict = conflicted
  preConflict.file.diskRevision = "1"
  preConflict.file.conflicted = false
  preConflict.focusMode = false
  gate?.resume(returning: try .encoded(WritingPreferencesResult(document: preConflict)))
  _ = try await conflictTask.value

  let afterConflict = try #require(client.writingDocuments[fileId]?.document)
  #expect(afterConflict.file.diskRevision == "2")
  #expect(afterConflict.file.conflicted == true)
}

#if os(macOS)
  @MainActor @Test func formatRefusesWhenStaleVersionChangedSelectedTextAndAppliesWhenUnchanged()
    async throws
  {
    let engine = try TextEngine("first line\ntarget phrase")
    let client = engine.client
    var currentFile = try #require(engine.view?.file)
    let fileId = currentFile.fileId
    let firstLines = [
      EditorLine(line: 0, text: "first line", highlights: []),
      EditorLine(line: 1, text: "target phrase", highlights: []),
    ]
    var currentLines = firstLines
    func showCurrentPage() {
      client.editorFiles[fileId] = EditorFileView(
        file: currentFile,
        viewport: FileReadResult(
          file: currentFile, source: .buffer, fromLine: 0, toLine: 2, lines: currentLines))
    }
    client.writingDocuments[fileId] = WritingDocumentView(
      document: WritingDocument(
        file: currentFile, kind: .text, section: .texts, sidecarRevision: "1",
        font: .reading_serif, focusMode: false, fullWidth: false))
    showCurrentPage()

    let range = SoyehtProtocol.TextRange(
      start: TextPosition(line: 1, column: 0), end: TextPosition(line: 1, column: 6))
    #expect(
      WritingViewportText.text(in: range, of: try #require(client.editorFiles[fileId]?.viewport))
        == "target")

    var formatAttempts = 0
    var shiftLinesOnStale = true
    client.requestStub = { method, _ in
      switch method {
      case .writingFormat:
        formatAttempts += 1
        if formatAttempts == 1 {
          currentFile.revision = "2"
          if shiftLinesOnStale {
            currentLines = [
              EditorLine(line: 0, text: "inserted above", highlights: []),
              EditorLine(line: 1, text: "first line", highlights: []),
              EditorLine(line: 2, text: "target phrase", highlights: []),
            ]
          } else {
            currentLines.append(EditorLine(line: 2, text: "appended below", highlights: []))
          }
          throw ClientFailure.remote(ErrorKind.stale_version.rawValue, "stale")
        }
        currentFile.revision = "3"
        return try .encoded(WritingFormatResult(file: currentFile))
      case .fileRead:
        return try .encoded(
          FileReadResult(
            file: currentFile, source: .buffer, fromLine: 0, toLine: UInt32(currentLines.count),
            lines: currentLines))
      default:
        throw ClientFailure.invalidFrame
      }
    }

    let error = await #expect(throws: ClientFailure.self) {
      _ = try await client.formatWritingDocument(fileId: fileId, range: range, kind: .bold)
    }
    #expect(error?.localizedDescription == WritingDisplayText.formatTextChanged)
    #expect(formatAttempts == 1, "must not retry format on shifted text")

    // An edit below the selection leaves the selected text intact, so retry applies.
    formatAttempts = 0
    shiftLinesOnStale = false
    currentFile.revision = "1"
    currentLines = firstLines
    client.writingDocuments[fileId]?.document.file = currentFile
    showCurrentPage()

    let result = try await client.formatWritingDocument(fileId: fileId, range: range, kind: .bold)
    #expect(result.file.revision == "3")
    #expect(formatAttempts == 2)
    client.drewWritingPage(fileId, revision: 3)

    // Sheet case: expectedText differs from current viewport, so format refuses before sending.
    formatAttempts = 0
    let sheetError = await #expect(throws: ClientFailure.self) {
      _ = try await client.formatWritingDocument(
        fileId: fileId, range: range, kind: .link, value: "https://example.com",
        expectedText: "different")
    }
    #expect(sheetError?.localizedDescription == WritingDisplayText.formatTextChanged)
    #expect(formatAttempts == 0)
  }

  @MainActor private func textWritingEngine(
    _ content: String
  ) throws -> (TextEngine, FileDocument) {
    let engine = try TextEngine(content)
    let file = try #require(engine.view?.file)
    engine.client.writingDocuments[file.fileId] = WritingDocumentView(
      document: WritingDocument(
        file: file, kind: .text, section: .texts, sidecarRevision: "0",
        font: .reading_serif, focusMode: false, fullWidth: false))
    return (engine, file)
  }

  @MainActor @Test func writingEventReloadsRemoteChangeBlocksStaleFormatAndAvoidsDoubleRead()
    async throws
  {
    let (engine, file) = try textWritingEngine("first line\ntarget phrase")
    let (client, fileId) = (engine.client, file.fileId)
    let baseStub = try #require(client.requestStub)

    var formatAttempts = 0
    var emitChangedDuringFormat = false
    client.requestStub = { method, params in
      guard method == .writingFormat else { return try await baseStub(method, params) }
      formatAttempts += 1
      engine.change(to: "**first line**\ntarget phrase")
      let updated = try #require(engine.view?.file)
      if emitChangedDuringFormat {
        try client.applyWritingEvent(
          .encoded(
            WritingChangedEvent(
              eventId: "fmt-ev", at: "", fileId: fileId, paneId: file.paneId,
              revision: updated.revision, sidecarRevision: "0")))
      }
      return try .encoded(WritingFormatResult(file: updated))
    }

    // Remote device changes text and sends only writing.changed: format must not run on old page.
    engine.change(to: "inserted above\nfirst line\ntarget phrase")
    try client.applyWritingEvent(
      .encoded(
        WritingChangedEvent(
          eventId: "ev-1", at: "", fileId: fileId, paneId: file.paneId,
          revision: "\(engine.revision)", sidecarRevision: "0")))
    let range = SoyehtProtocol.TextRange(
      start: TextPosition(line: 1, column: 0), end: TextPosition(line: 1, column: 6))
    let err = await #expect(throws: ClientFailure.self) {
      _ = try await client.formatWritingDocument(fileId: fileId, range: range, kind: .bold)
    }
    #expect(err?.localizedDescription == WritingDisplayText.formatTextChanged)
    #expect(formatAttempts == 0)

    // Another remote writing.changed triggers a reload of the page on its own.
    engine.change(to: "remote line\ntarget phrase")
    let readsBefore = engine.reads
    try client.applyWritingEvent(
      .encoded(
        WritingChangedEvent(
          eventId: "ev-2", at: "", fileId: fileId, paneId: file.paneId,
          revision: "\(engine.revision)", sidecarRevision: "0")))
    try await until {
      engine.reads > readsBefore
        && client.editorFiles[fileId]?.viewport?.lines.first?.text == "remote line"
    }

    // Local device formats and receives writing.changed during format: reads only once.
    emitChangedDuringFormat = true
    let readsBeforeLocal = engine.reads
    let line0 = SoyehtProtocol.TextRange(
      start: TextPosition(line: 0, column: 0), end: TextPosition(line: 0, column: 11))
    _ = try await client.formatWritingDocument(fileId: fileId, range: line0, kind: .bold)
    try await until { client.editorRefreshTasks[fileId] == nil }
    #expect(engine.reads == readsBeforeLocal + 1)

    // Unsent typing is never lost when a remote writing.changed arrives.
    engine.refusal = .timeout
    client.enqueueEditorEdits(
      fileId: fileId,
      edits: [
        TextEdit(
          range: .init(
            start: TextPosition(line: 0, column: 0), end: TextPosition(line: 0, column: 0)),
          text: "X")
      ])
    try await until { client.editorWriteQueues[fileId]?.halt == .unanswered }
    let readsBeforeUnsent = engine.reads
    engine.change(to: "other\ntarget phrase")
    try client.applyWritingEvent(
      .encoded(
        WritingChangedEvent(
          eventId: "ev-3", at: "", fileId: fileId, paneId: file.paneId,
          revision: "\(engine.revision)", sidecarRevision: "0")))
    try await until { client.editorRefreshTasks[fileId] == nil }
    #expect(client.hasUnacknowledgedEdits(fileId))
    #expect(engine.reads == readsBeforeUnsent)
  }

  @MainActor @Test func formatSucceedsOnFreshlyTypedTextWhenExpectedTextComesFromViewportSource()
    async throws
  {
    let (engine, file) = try textWritingEngine("hello world")
    let (client, fileId) = (engine.client, file.fileId)
    let baseStub = try #require(client.requestStub)

    var text = WritingViewportText()
    let caret = EditorCaretKeeper()
    _ = text.take(try #require(engine.view), selection: NSRange(), caret: caret, in: client)

    let inserted = client.type(
      "very ", over: NSRange(location: 0, length: 0), in: &text, caret: caret, of: fileId)
    #expect(inserted != nil)
    #expect(text.source == "very hello world")
    #expect(client.editorFiles[fileId]?.viewport?.lines.first?.text == "hello world")

    var formatted = false
    client.requestStub = { method, params in
      guard method == .writingFormat else { return try await baseStub(method, params) }
      formatted = true
      engine.change(to: "**very **hello world")
      return try .encoded(WritingFormatResult(file: try #require(engine.view?.file)))
    }

    let selected = NSRange(location: 0, length: 5)
    let range = try #require(text.wireRange(selected))
    let expected = try #require(text.text(in: selected))
    #expect(expected == "very ")

    _ = try await client.formatWritingDocument(
      fileId: fileId, range: range, kind: .bold, expectedText: expected)
    #expect(formatted)
    #expect(client.editorFiles[fileId]?.viewport?.lines.first?.text == "**very **hello world")
  }

  @MainActor @Test func collapsedFormatRefusesWhenLineAtCaretChanged() async throws {
    let (engine, file) = try textWritingEngine("first line\ntarget line")
    let (client, fileId) = (engine.client, file.fileId)
    let baseStub = try #require(client.requestStub)
    var formatAttempts = 0
    client.requestStub = { method, params in
      guard method == .writingFormat else { return try await baseStub(method, params) }
      formatAttempts += 1
      engine.change(to: "inserted above\nfirst line\ntarget line")
      throw ClientFailure.remote(ErrorKind.stale_version.rawValue, "stale")
    }
    let caret = SoyehtProtocol.TextRange(
      start: TextPosition(line: 1, column: 0), end: TextPosition(line: 1, column: 0))
    let error = await #expect(throws: ClientFailure.self) {
      _ = try await client.formatWritingDocument(
        fileId: fileId, range: caret, kind: .image, expectedText: "")
    }
    #expect(error?.localizedDescription == WritingDisplayText.formatTextChanged)
    #expect(formatAttempts == 1)
  }

  @MainActor @Test func imageFormatTargetRefusesShiftedLineAndAllowsEditedLine() async throws {
    let (engine, file) = try textWritingEngine("Hello\nother")
    let (client, fileId) = (engine.client, file.fileId)
    let baseStub = try #require(client.requestStub)
    var (text, caret, formatCount) = (WritingViewportText(), EditorCaretKeeper(), 0)
    _ = text.take(try #require(engine.view), selection: NSRange(), caret: caret, in: client)
    client.requestStub = { method, params in
      guard method == .writingFormat else { return try await baseStub(method, params) }
      formatCount += 1
      return try .encoded(WritingFormatResult(file: try #require(engine.view?.file)))
    }
    func remote(_ content: String, _ id: String) throws {
      engine.change(to: content)
      try client.applyWritingEvent(
        .encoded(
          WritingChangedEvent(
            eventId: id, at: "", fileId: fileId, paneId: file.paneId,
            revision: "\(engine.revision)", sidecarRevision: "0")))
    }
    func imageAt(_ loc: Int) async throws {
      let at = NSRange(location: loc, length: 0)
      _ = try await client.formatWritingDocument(
        fileId: fileId, range: try #require(text.wireRange(at)), kind: .image,
        expectedText: try #require(text.formatTarget(in: at)))
    }

    let end = NSRange(location: text.source.utf16.count, length: 0)
    #expect(client.type("\nnew line", over: end, in: &text, caret: caret, of: fileId) != nil)
    try await until { engine.isSettled }
    try remote("above\nHello\nother\nnew line", "ev-shift")
    let err = await #expect(throws: ClientFailure.self) {
      try await imageAt(text.source.utf16.count)
    }
    #expect(err?.localizedDescription == WritingDisplayText.formatTextChanged && formatCount == 0)

    _ = text.take(try #require(engine.view), selection: NSRange(), caret: caret, in: client)
    let editAt = NSRange(location: 11, length: 0)
    #expect(client.type(" world", over: editAt, in: &text, caret: caret, of: fileId) != nil)
    try await until { engine.isSettled }
    try remote("above\nHello world\nchanged\nnew line", "ev-other")
    try await imageAt(8)
    #expect(formatCount == 1)
  }

  @MainActor @Test func typingWaitsUntilPostFormatAndPostVariantPageIsDrawn() async throws {
    let pane = try WritingSurface("hello", .text)
    let (engine, client) = (pane.engine, pane.engine.client)
    engine.mode = .writing
    let file = try #require(engine.view?.file)
    let fileId = file.fileId
    let doc = WritingDocument(
      file: file, kind: .screenplay, section: .screenplays, sidecarRevision: "0",
      font: .reading_serif, focusMode: false, fullWidth: false)
    client.writingDocuments[fileId] = WritingDocumentView(
      document: doc, structure: writingStructure(doc))
    let baseStub = try #require(client.requestStub)
    var (rewriteGate, rewriteStarted, formatMode): (HeldGate?, Bool, Int) = (nil, false, 0)
    client.requestStub = { method, params in
      switch method {
      case .writingFormat:
        rewriteStarted = true
        if let gate = rewriteGate { await gate.wait() }
        if formatMode == 1 { throw ClientFailure.remote(ErrorKind.internal_error.rawValue, "bad") }
        if formatMode == 0 { engine.change(to: "**hello**") }
        return try .encoded(WritingFormatResult(file: try engine.page(from: 0).file))
      case .writingVariantSelect:
        rewriteStarted = true
        if let gate = rewriteGate { await gate.wait() }
        engine.change(to: "alternate line")
        var next = try #require(client.writingDocuments[fileId]?.document)
        next.file = try engine.page(from: 0).file
        let variants = WritingLineVariants(
          lineId: "element-0", line: 0, alternates: [], selectedIndex: 0)
        return try .encoded(WritingVariantResult(document: next, variants: variants))
      default: return try await baseStub(method, params)
      }
    }
    @MainActor func verifyHold(
      expected: String, _ action: @escaping @MainActor () async throws -> Void
    ) async throws {
      let (inFlight, readGate) = (HeldGate(), HeldGate())
      var readStarted = false
      (rewriteGate, rewriteStarted) = (inFlight, false)
      engine.beforeRead = { _ in
        readStarted = true
        await readGate.wait()
      }
      let task = Task { try await action() }
      try await until { rewriteStarted }
      #expect(try !pane.takes("!"), "held while rewrite is in flight")
      #expect(client.replayWritingHistory(fileId, .undo) == nil)
      rewriteGate = nil
      await inFlight.open()
      try await until { readStarted }
      #expect(try !pane.takes("!"))
      engine.beforeRead = nil
      await readGate.open()
      try await task.value
      #expect(try !pane.takes("!"))
      try pane.draw()
      #expect(pane.source == expected)
      try pane.click(line: 0)
      #expect(try pane.takes("!"))
      try await pane.settle()
      #expect(engine.text == expected + "!")
    }

    let range = SoyehtProtocol.TextRange(
      start: TextPosition(line: 0, column: 0), end: TextPosition(line: 0, column: 5))
    try await verifyHold(expected: "**hello**") {
      _ = try await client.formatWritingDocument(fileId: fileId, range: range, kind: .bold)
    }
    let current = try #require(client.writingDocuments[fileId]?.document)
    client.writingDocuments[fileId]?.structure = writingStructure(current)
    try await verifyHold(expected: "alternate line") {
      _ = try await client.selectWritingVariant(
        fileId: fileId, lineId: "element-0", variantId: "v2")
    }
    formatMode = 1
    await #expect(throws: ClientFailure.self) {
      _ = try await client.formatWritingDocument(fileId: fileId, range: range, kind: .bold)
    }
    #expect(try client.writingHistoryHolds[fileId] == nil && pane.takes("?"))
    formatMode = 2
    _ = try await client.formatWritingDocument(fileId: fileId, range: range, kind: .bold)
    #expect(try client.writingHistoryHolds[fileId] == nil && pane.takes("."))
  }
#endif

@MainActor @Test(arguments: [false, true])
func aTakeIsNotAskedForALineThatMoved(eventCameFirst: Bool) async throws {
  let (client, document) = loadedWritingClient(kind: .screenplay)
  client.connected = true
  var newer = document.file
  newer.revision = "2"
  if eventCameFirst { client.writingDocuments[newer.fileId]?.document.file = newer }
  var asked = 0
  client.requestStub = { method, _ in
    guard method != .writingVariantRequest else {
      asked += 1
      throw ClientFailure.remote(ErrorKind.stale_version.rawValue, "stale")
    }
    guard method == .fileRead else { throw ClientFailure.invalidFrame }
    return try .encoded(
      FileReadResult(
        file: newer, source: .buffer, fromLine: 0, toLine: 1,
        lines: [EditorLine(line: 0, text: "INT. KITCHEN - NIGHT", highlights: [])]))
  }
  let error = await #expect(throws: ClientFailure.self) {
    _ = try await client.requestWritingVariant(
      fileId: newer.fileId, lineId: "element-0", agentPaneId: "agent-1")
  }
  #expect(error?.localizedDescription == WritingDisplayText.takeTextChanged)
  #expect(asked == (eventCameFirst ? 0 : 1))
}

@MainActor @Test(arguments: [WritingKind.screenplay, .presentation])
func reopeningOpenWritingDocumentKeepsStructureAndReadyState(kind: WritingKind) async throws {
  let (client, document) = loadedWritingClient(kind: kind)
  let fileId = document.file.fileId
  var pane = writingPane()
  pane.writingKind = kind
  pane.writingSection = document.section
  client.upsertPane(pane)
  let viewport = try #require(client.editorFiles[fileId]?.viewport)

  client.requestStub = { method, _ in
    guard method == .writingDocumentOpen else { throw ClientFailure.invalidFrame }
    return try .encoded(
      WritingDocumentOpenResult(document: document, pane: pane, viewport: viewport))
  }

  _ = try await client.openWritingDocument(
    workspaceId: pane.workspaceId, path: document.file.path, kind: kind)
  #expect(client.writingDocuments[fileId]?.structure != nil)
  #expect(client.writingPaneLoad(pane.paneId) == .ready)
}

@MainActor @Test func sheetFailureTracksBusyPerShowingAndSkipsClosedSheetFollowUp() async {
  let client = EngineClient(socket: "/tmp/sheet-failure-showing.sock")
  let failure = SheetFailure()
  var closedAfterAnswer = 0
  var firstGate: CheckedContinuation<String, Error>?

  let first = failure.run(in: client) {
    try await withCheckedThrowingContinuation { firstGate = $0 }
  } ifStillOpen: { _ in
    closedAfterAnswer += 1
  }
  #expect(failure.isBusy)
  while firstGate == nil { await Task.yield() }

  // Closing frees the next showing immediately and suppresses the late answer's follow-up.
  failure.close()
  #expect(!failure.isBusy)

  var secondGate: CheckedContinuation<String, Error>?
  let second = failure.run(in: client) {
    try await withCheckedThrowingContinuation { secondGate = $0 }
  } ifStillOpen: { _ in
    closedAfterAnswer += 1
  }
  #expect(failure.isBusy)
  while secondGate == nil { await Task.yield() }

  firstGate?.resume(returning: "first")
  await first.value
  #expect(closedAfterAnswer == 0)
  #expect(failure.isBusy)

  // A failure on the open showing shows inline and frees the button for retry.
  secondGate?.resume(throwing: ClientFailure.remote("internal_error", "rejected"))
  await second.value
  #expect(!failure.isBusy)
  #expect(failure.notice?.message.contains("rejected") == true)
  #expect(client.problem == nil)

  // A success on the open showing runs its follow-up; a failure inside it still shows inline.
  let third = failure.run(in: client) {
    "ok"
  } ifStillOpen: { _ in
    closedAfterAnswer += 1
    throw ClientFailure.remote("internal_error", "commit")
  }
  await third.value
  #expect(closedAfterAnswer == 1)
  #expect(!failure.isBusy)
  #expect(failure.notice?.message.contains("commit") == true)
}
