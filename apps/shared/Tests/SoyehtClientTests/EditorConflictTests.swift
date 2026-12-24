import SoyehtProtocol
import Testing

@testable import SoyehtClient

/// Plays the engine for a file whose draft conflicts with the disk (ADR 0047): a choice made on
/// another draft or disk version than the engine's, or after the conflict ended, is refused as
/// stale, and a page past the end of the text is refused too. A write is answered as by the
/// engine in which a key typed still ends a conflict, by keeping the draft.
@MainActor private final class ConflictEngine {
  var file = document()
  var draftText = "draft"
  var diskText = "outside"
  var diskLines: UInt32 = 1
  var away = false
  /// It reads `keep` over and answers with the conflict open.
  var ignoresKeep = false
  var refusedReads = 0
  /// The answer a write got the first time, given again when the client sends it again.
  var replayedWrite: FileDocument?
  private(set) var requests: [(method: RequestMethod, params: JsonValue)] = []

  var methods: [RequestMethod] { requests.map(\.method) }

  func answer(_ method: RequestMethod, _ params: JsonValue) throws -> JsonValue {
    requests.append((method, params))
    if away { throw ClientFailure.disconnected }
    switch method {
    case .fileSave: return try save(params.decoded(FileSaveParams.self))
    case .fileRead: return try read(params.decoded(FileReadParams.self))
    case .fileWrite: return try write(params.decoded(FileWriteParams.self))
    case .fileUndo, .fileRedo:
      return try .encoded(FileUndoResult(file: file, applied: false, changedLines: []))
    default: throw ClientFailure.invalidFrame
    }
  }

  private func save(_ request: FileSaveParams) throws -> JsonValue {
    if let keep = request.keep, !ignoresKeep {
      guard file.conflicted, request.baseRevision == file.revision,
        request.diskRevision == file.diskRevision
      else { throw ClientFailure.remote(ErrorKind.stale_version.rawValue, "Stale choice") }
      file.conflicted = false
      if keep == .disk {
        file.revision = "3"
        file.dirty = false
        file.lineCount = diskLines
      }
    }
    return try .encoded(FileSaveResult(file: file))
  }

  private func write(_ request: FileWriteParams) throws -> JsonValue {
    if let replayedWrite {
      return try .encoded(FileWriteResult(file: replayedWrite, changedLines: []))
    }
    guard request.baseRevision == file.revision else {
      throw ClientFailure.remote(ErrorKind.stale_version.rawValue, "Stale write")
    }
    file.revision = String((UInt64(file.revision) ?? 0) + 1)
    (file.conflicted, file.dirty) = (false, true)
    draftText = request.edits.map(\.text).joined() + draftText
    return try .encoded(FileWriteResult(file: file, changedLines: [0]))
  }

  private func read(_ request: FileReadParams) throws -> JsonValue {
    if refusedReads > 0 {
      refusedReads -= 1
      throw ClientFailure.remote(ErrorKind.internal_error.rawValue, "Read refused")
    }
    guard request.fromLine < file.lineCount else {
      throw ClientFailure.remote(ErrorKind.invalid_params.rawValue, "Invalid position")
    }
    return try .encoded(
      page(of: file, from: request.fromLine, text: file.dirty ? draftText : diskText))
  }
}

private func document() -> FileDocument {
  FileDocument(
    fileId: "file-1", paneId: "editor-pane", workspaceId: "workspace-1",
    path: "Sources/main.swift", language: .swift, revision: "2", diskRevision: "2",
    lineCount: 1, byteCount: "8", dirty: true, conflicted: true, watching: true)
}

private func page(of file: FileDocument, from: UInt32, text: String) -> FileReadResult {
  FileReadResult(
    file: file, source: .buffer, fromLine: from, toLine: from + 1,
    lines: [EditorLine(line: from, text: text, highlights: [])])
}

private func conflict(draftRevision: String = "2", diskRevision: String) throws -> JsonValue {
  try .encoded(
    FileConflictEvent(
      eventId: "1", at: "2026-10-23T12:00:00Z", fileId: "file-1", baseRevision: "1",
      draftRevision: draftRevision, diskRevision: diskRevision))
}

/// A client that shows the draft of a file in conflict, told by the engine's event.
@MainActor private func client(
  of engine: ConflictEngine, from: UInt32 = 0
) throws -> EngineClient {
  let client = EngineClient(socket: "/tmp/editor-conflict.sock")
  client.requestStub = { try engine.answer($0, $1) }
  client.connectionActor = Actor(role: .human_local, client: "mac")
  client.lastOffered = [EngineCapability.conflict_choice.rawValue]
  client.editorFiles["file-1"] = EditorFileView(
    file: engine.file, viewport: page(of: engine.file, from: from, text: engine.draftText))
  try client.applyEditorEvent(.fileConflict, conflict(diskRevision: "2"))
  return client
}

@MainActor private func asks(_ client: EngineClient) -> Bool {
  client.editorFiles["file-1"]?.file.conflicted == true
}

@MainActor @Test func keepingTheDraftIsASaveThatNamesIt() async throws {
  let engine = ConflictEngine()
  let client = try client(of: engine)

  try await client.keepEditorDraft(of: engine.file)

  #expect(engine.methods == [.fileSave, .fileRead])
  let sent = try #require(engine.requests.first).params.decoded(FileSaveParams.self)
  #expect(sent.keep == .draft)
  #expect(sent.baseRevision == "2")
  #expect(sent.diskRevision == "2")
  #expect(!asks(client))
  #expect(client.editorFiles["file-1"]?.conflict == nil)
}

@MainActor @Test func theChoiceNamesTheTextsOnScreenAndNotOnesThatArrivedSince() async throws {
  let engine = ConflictEngine()
  let client = try client(of: engine)
  let shown = try #require(client.editorFiles["file-1"]).file
  (engine.file.revision, engine.file.diskRevision) = ("5", "4")
  try client.applyEditorEvent(.fileConflict, conflict(draftRevision: "5", diskRevision: "4"))

  await #expect(throws: ClientFailure.self) {
    try await client.resolveEditorConflict(keeping: .draft, of: shown)
  }

  let sent = try #require(engine.requests.first).params.decoded(FileSaveParams.self)
  #expect(sent.baseRevision == "2")
  #expect(sent.diskRevision == "2")
  #expect(asks(client))
}

/// The draft or the disk text changed, and no event has told this client yet.
@MainActor @Test(arguments: ["draft", "disk"])
func aRefusedChoiceReadsTheFileAgainAndKeepsTheQuestionOpen(changed: String) async throws {
  for keep in FileConflictChoice.allCases {
    let engine = ConflictEngine()
    let client = try client(of: engine)
    let shown = engine.file
    if changed == "draft" { engine.file.revision = "5" } else { engine.file.diskRevision = "4" }

    do {
      try await client.resolveEditorConflict(keeping: keep, of: shown)
      Issue.record("a choice made on older texts was accepted")
    } catch {
      #expect(error.localizedDescription == ClientPolicy.editorConflictChanged)
    }

    #expect(engine.methods == [.fileSave, .fileRead])
    #expect(asks(client))
    #expect(client.editorFiles["file-1"]?.conflict != nil)
    #expect(client.editorFiles["file-1"]?.file.revision == engine.file.revision)
    #expect(client.editorFiles["file-1"]?.file.diskRevision == engine.file.diskRevision)
    #expect(client.editorFiles["file-1"]?.viewport?.lines.first?.text == engine.draftText)
  }
}

/// Another device goes on typing into the draft, so the person taps again and again.
@MainActor @Test func choicesRefusedOneAfterAnotherLeaveOneQuestionOnScreen() async throws {
  let engine = ConflictEngine()
  let client = try client(of: engine)

  for revision in ["3", "4", "5"] {
    let shown = try #require(client.editorFiles["file-1"]).file
    engine.file.revision = revision
    await #expect(throws: ClientFailure.self) {
      try await client.resolveEditorConflict(keeping: .draft, of: shown)
    }
    let view = try #require(client.editorFiles["file-1"])
    #expect(view.file.revision == revision)
    #expect(view.conflict != nil)
    #expect(
      view.notices(offering: FileNoticeAction.writingPane, canChoose: true).map(\.actions)
        == [[.keepDraft, .useDisk]])
  }

  try await client.keepEditorDraft(of: try #require(client.editorFiles["file-1"]).file)
  #expect(!asks(client))
  #expect(engine.methods.filter { $0 == .fileSave }.count == 4)
}

@MainActor @Test func keepingTheDiskTextClearsTheRecordAndReadsThePageAgain() async throws {
  let engine = ConflictEngine()
  let client = try client(of: engine)

  try await client.resolveEditorConflict(keeping: .disk, of: engine.file)

  #expect(engine.methods == [.fileSave, .fileRead])
  #expect(try #require(engine.requests.first).params["keep"].string == "disk")
  #expect(!asks(client))
  #expect(client.editorFiles["file-1"]?.conflict == nil)
  #expect(client.editorFiles["file-1"]?.viewport?.lines.first?.text == engine.diskText)
}

/// The other device chose first, or the same choice is sent again after a lost answer: what
/// this one then shows is what the engine says, with no question left and nothing to report.
@MainActor @Test func aLateChoiceReadsTheFileAndEndsTheQuestion() async throws {
  for keep in FileConflictChoice.allCases {
    let engine = ConflictEngine()
    let client = try client(of: engine)
    let shown = engine.file
    engine.file.conflicted = false
    engine.file.dirty = false

    try await client.resolveEditorConflict(keeping: keep, of: shown)

    #expect(engine.methods == [.fileSave, .fileRead])
    #expect(!asks(client))
    #expect(client.editorFiles["file-1"]?.conflict == nil)
    #expect(client.editorFiles["file-1"]?.viewport?.lines.first?.text == engine.diskText)
  }
}

/// Without `conflict-choice` in what it offers, an engine reads `keep` over: none is sent.
@MainActor @Test func anEngineThatOffersNoChoiceIsSentNone() async throws {
  for keep in FileConflictChoice.allCases {
    let engine = ConflictEngine()
    let client = try client(of: engine)
    client.lastOffered = [EngineCapability.terminal.rawValue]

    do {
      try await client.resolveEditorConflict(keeping: keep, of: engine.file)
      Issue.record("a choice the engine cannot take looked done")
    } catch {
      #expect(error.localizedDescription == ClientPolicy.editorConflictNotTaken)
    }

    #expect(engine.requests.isEmpty)
    #expect(asks(client))
  }
}

@MainActor @Test func anAnswerWithTheConflictStillOpenLeavesTheQuestionAndSaysSo() async throws {
  for keep in FileConflictChoice.allCases {
    let engine = ConflictEngine()
    engine.ignoresKeep = true
    let client = try client(of: engine)

    do {
      try await client.resolveEditorConflict(keeping: keep, of: engine.file)
      Issue.record("a choice the engine did not take looked done")
    } catch {
      #expect(error.localizedDescription == ClientPolicy.editorConflictNotTaken)
    }

    #expect(engine.methods == [.fileSave])
    #expect(asks(client))
    #expect(client.editorFiles["file-1"]?.conflict != nil)
    #expect(client.editorFiles["file-1"]?.viewport?.lines.first?.text == engine.draftText)
  }
}

@MainActor @Test func aDiskTextShorterThanThePageOnScreenIsReadFromTheTop() async throws {
  let engine = ConflictEngine()
  engine.file.lineCount = 50
  engine.diskLines = 3
  let client = try client(of: engine, from: 40)

  try await client.resolveEditorConflict(keeping: .disk, of: engine.file)

  #expect(client.editorFiles["file-1"]?.viewport?.fromLine == 0)
  #expect(client.editorFiles["file-1"]?.viewport?.lines.first?.text == engine.diskText)
}

@MainActor @Test func theDraftKeptOnAnotherDeviceEndsTheQuestionHere() async throws {
  let engine = ConflictEngine()
  let client = try client(of: engine)
  var saved = engine.file
  saved.conflicted = false
  saved.dirty = false

  try client.applyEditorEvent(
    .fileSaved,
    .encoded(
      FileSavedEvent(
        eventId: "2", at: "2026-10-23T12:00:01Z", file: saved,
        by: FileAuthor(actor: Actor(role: .human_device, client: "ios"), name: "you"))))

  #expect(!asks(client))
  #expect(client.editorFiles["file-1"]?.conflict == nil)
}

/// The other client is told with `file.changed_on_disk` alone, and no `file.saved` follows. It
/// drops its question and nothing else: a kept draft leaves its page as it is, with the caret in
/// it, and a kept disk text is what it shows. The client that chose is told the same event.
@MainActor
@Test(arguments: [
  (FileConflictChoice.draft, false), (.draft, true), (.disk, false),
])
func theChoiceMadeByOneClientEndsTheQuestionOfBoth(
  keep: FileConflictChoice, typing: Bool
) async throws {
  let engine = ConflictEngine()
  let chooser = try client(of: engine)
  let other = try client(of: engine)
  other.connected = true
  let before = try #require(other.editorFiles["file-1"]?.viewport)

  try await chooser.resolveEditorConflict(keeping: keep, of: engine.file)
  let told = try JsonValue.encoded(
    FileChangedOnDiskEvent(
      eventId: "2", at: "2026-10-23T12:00:01Z", fileId: "file-1", diskRevision: "2",
      changedLines: keep == .disk ? [0] : []))
  let asked = engine.requests.count
  if typing {
    let start = TextPosition(line: 0, column: 0)
    other.enqueueEditorEdits(
      fileId: "file-1", edits: [TextEdit(range: TextRange(start: start, end: start), text: "z")])
  }
  try other.applyEditorEvent(.fileChangedOnDisk, told)
  await other.settleEditorWrites("file-1")
  await other.editorRefreshTasks["file-1"]?.value
  let sent = engine.requests.dropFirst(asked).map(\.method)
  chooser.connected = true
  try chooser.applyEditorEvent(.fileChangedOnDisk, told)
  await chooser.editorRefreshTasks["file-1"]?.value

  for client in [chooser, other] {
    let view = try #require(client.editorFiles["file-1"])
    #expect(!asks(client))
    #expect(view.conflict == nil)
    #expect(view.notices(offering: FileNoticeAction.writingPane, canChoose: true).isEmpty)
    #expect(FileState(view) == (keep == .draft ? .unsaved : .saved))
    #expect(client.problem == nil)
  }
  let view = try #require(other.editorFiles["file-1"])
  #expect(other.editorNavigationTarget == nil)
  #expect(sent == (typing ? [.fileWrite, .fileRead] : [.fileRead]))
  if keep == .disk {
    #expect(view.viewport?.lines.first?.text == engine.diskText)
    #expect(chooser.editorFiles["file-1"]?.viewport?.lines.first?.text == engine.diskText)
  } else if typing {
    #expect(view.viewport?.lines.first?.text == "z" + before.lines[0].text)
  } else {
    // The text views render again only when these change.
    #expect(view.changedLines.isEmpty)
    #expect(view.viewport?.file.revision == before.file.revision)
    #expect(view.viewport?.fromLine == before.fromLine)
    #expect(view.viewport?.toLine == before.toLine)
    #expect(view.viewport?.lines.map(\.text) == before.lines.map(\.text))
  }
}

/// The disk text kept elsewhere ends above the line this page starts at, so the read the event
/// asks for is refused. Coming back to the pane reads the file from the top.
@MainActor @Test func aPaneLeftInConflictReadsItsShorterDiskTextWhenItComesBack() async throws {
  let engine = ConflictEngine()
  engine.file.lineCount = 3000
  let client = try client(of: engine, from: 2500)
  client.connected = true
  client.panes = [
    Pane(
      paneId: "editor-pane", workspaceId: "workspace-1", name: "main.swift", cwd: "/repo",
      mode: .editor, state: .idle, source: .protocol, confidence: 1, phrase: "editing",
      generation: 1, cols: 80, rows: 24, record: false)
  ]
  (engine.file.conflicted, engine.file.dirty, engine.file.lineCount) = (false, false, 1)

  await client.loadEditorPane("editor-pane")

  #expect(!asks(client))
  #expect(client.editorFiles["file-1"]?.conflict == nil)
  #expect(client.editorFiles["file-1"]?.viewport?.fromLine == 0)
  #expect(client.editorFiles["file-1"]?.viewport?.lines.first?.text == engine.diskText)
}

@MainActor @Test func theDiskTextKeptOnAnotherDeviceEndsTheQuestionHere() async throws {
  let engine = ConflictEngine()
  let client = try client(of: engine)
  client.connected = true
  engine.file.conflicted = false
  engine.file.dirty = false

  try client.applyEditorEvent(
    .fileChangedOnDisk,
    .encoded(
      FileChangedOnDiskEvent(
        eventId: "2", at: "2026-10-23T12:00:01Z", fileId: "file-1", diskRevision: "2",
        changedLines: [0])))
  await client.editorRefreshTasks["file-1"]?.value

  #expect(engine.methods == [.fileRead])
  #expect(!asks(client))
  #expect(client.editorFiles["file-1"]?.conflict == nil)
  #expect(client.editorFiles["file-1"]?.viewport?.lines.first?.text == engine.diskText)
}

@MainActor private func type(_ text: String, into client: EngineClient) async {
  let start = TextPosition(line: 0, column: 0)
  client.enqueueEditorEdits(
    fileId: "file-1", edits: [TextEdit(range: TextRange(start: start, end: start), text: text)])
  await client.settleEditorWrites("file-1")
}

/// The choice was taken and the read after it was refused, so the page on screen is still the
/// draft. A key typed on it is refused, which reads the disk text, and the next one is taken.
@MainActor @Test func aDiskChoiceWhoseReadFailsLetsNoKeyIntoTheDiskText() async throws {
  let engine = ConflictEngine()
  let client = try client(of: engine)
  client.connected = true
  engine.refusedReads = 1

  await #expect(throws: ClientFailure.self) {
    try await client.resolveEditorConflict(keeping: .disk, of: engine.file)
  }
  #expect(!asks(client))
  #expect(client.editorFiles["file-1"]?.viewport?.lines.first?.text == engine.draftText)

  await type("z", into: client)
  #expect(engine.draftText == "draft")
  #expect(client.editorFiles["file-1"]?.viewport?.lines.first?.text == engine.diskText)

  await type("y", into: client)
  await client.editorRefreshTasks["file-1"]?.value
  #expect(engine.draftText == "ydraft")
}

/// A connection lost after a write was done sends it again, and the answer is the first one,
/// from before the disk changed. The question the newer state asked stays on screen.
@MainActor @Test func anAnswerFromBeforeTheConflictDoesNotEndIt() async throws {
  let engine = ConflictEngine()
  let client = try client(of: engine)
  client.connected = true
  var first = engine.file
  (first.diskRevision, first.conflicted) = ("1", false)
  engine.replayedWrite = first

  await type("z", into: client)

  #expect(asks(client))
  #expect(client.editorFiles["file-1"]?.conflict != nil)
  #expect(client.editorFiles["file-1"]?.file.diskRevision == "2")
  await client.editorRefreshTasks["file-1"]?.value
  #expect(engine.methods == [.fileWrite, .fileRead])
  #expect(asks(client))
}

/// An empty edit would be a change of the draft that nobody made, and a choice nobody took
/// would end the conflict. This pins that the client sends neither.
@MainActor @Test func typingUndoAndRedoSendNoChoiceAndNoEmptyEdit() async throws {
  let engine = ConflictEngine()
  let client = try client(of: engine)
  let start = TextPosition(line: 0, column: 0)

  client.enqueueEditorEdits(
    fileId: "file-1", edits: [TextEdit(range: TextRange(start: start, end: start), text: "z")])
  await client.settleEditorWrites("file-1")
  try await client.replayEditorHistory("file-1", direction: .undo)
  try await client.replayEditorHistory("file-1", direction: .redo)

  // Whether an edit ends a conflict is the engine's rule; what is sent is the client's.
  #expect(engine.methods.filter { $0 != .fileRead } == [.fileWrite, .fileUndo, .fileRedo])
  let written = try #require(engine.requests.first).params.decoded(FileWriteParams.self)
  #expect(written.edits.map(\.text) == ["z"])
}

@MainActor @Test func aChoiceTheEngineCannotHearLeavesTheQuestionOpenAndSaysSo() async throws {
  for keep in FileConflictChoice.allCases {
    let engine = ConflictEngine()
    let client = try client(of: engine)
    engine.away = true

    do {
      try await client.resolveEditorConflict(keeping: keep, of: engine.file)
      Issue.record("a choice nobody received was taken as made")
    } catch {
      #expect(error.localizedDescription == ClientFailure.disconnected.errorDescription)
    }

    #expect(engine.methods == [.fileSave])
    #expect(asks(client))
    #expect(client.editorFiles["file-1"]?.conflict != nil)
  }
}
