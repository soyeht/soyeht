import SoyehtProtocol
import Testing

@testable import SoyehtClient

/// Plays the engine for a file whose draft conflicts with the disk (ADR 0047): a choice made on
/// another draft or disk version than the engine's, or after the conflict ended, is refused as
/// stale, and a page past the end of the text is refused too. A write is answered as by the
/// engine in which a key typed still ends a conflict, by keeping the draft, or, with
/// `editKeepsConflict`, as by the engine in which only a choice ends it.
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
  var editKeepsConflict = false
  private(set) var taken: [FileConflictChoice] = []
  private(set) var requests: [(method: RequestMethod, params: JsonValue)] = []

  var methods: [RequestMethod] { requests.map(\.method) }

  func answer(_ method: RequestMethod, _ params: JsonValue) throws -> JsonValue {
    // Asked before each command, and answered also by an engine that goes `away` just after.
    if method == .engineStatus { return .object([:]) }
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
      taken.append(keep)
      if keep == .disk {
        file.revision = nextRevision()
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
    file.revision = nextRevision()
    (file.conflicted, file.dirty) = (file.conflicted && editKeepsConflict, true)
    draftText = request.edits.map(\.text).joined() + draftText
    return try .encoded(FileWriteResult(file: file, changedLines: [0]))
  }

  private func nextRevision() -> String { String((UInt64(file.revision) ?? 0) + 1) }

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
  client.connected = true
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

/// No question is left, and the page on screen is the disk text.
@MainActor private func expectDiskTextShown(_ client: EngineClient, of engine: ConflictEngine) {
  #expect(!asks(client))
  #expect(client.editorFiles["file-1"]?.conflict == nil)
  #expect(client.editorFiles["file-1"]?.viewport?.lines.first?.text == engine.diskText)
}

/// The choice is refused, and `sentence` says why.
@MainActor private func expectRefused(
  _ keep: FileConflictChoice, of shown: FileDocument, by client: EngineClient,
  saying sentence: String
) async {
  do {
    try await client.resolveEditorConflict(keeping: keep, of: shown)
    Issue.record("a choice that had to be refused was accepted")
  } catch {
    #expect(error.localizedDescription == sentence)
  }
}

@MainActor @Test func keepingTheDraftIsASaveThatNamesIt() async throws {
  let engine = ConflictEngine()
  let client = try client(of: engine)

  try await client.resolveEditorConflict(keeping: .draft, of: engine.file)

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

    await expectRefused(
      keep, of: shown, by: client, saying: ClientPolicy.editorConflictChanged)

    #expect(engine.methods == [.fileSave, .fileRead])
    #expect(asks(client))
    #expect(client.editorFiles["file-1"]?.conflict != nil)
    #expect(client.editorFiles["file-1"]?.file.revision == engine.file.revision)
    #expect(client.editorFiles["file-1"]?.file.diskRevision == engine.file.diskRevision)
    #expect(client.editorFiles["file-1"]?.viewport?.lines.first?.text == engine.draftText)
  }
}

/// The conflict stands, and the person is offered both answers.
@MainActor private func expectBothAnswers(_ view: EditorFileView) {
  #expect(view.conflict != nil)
  #expect(
    view.notices(offering: FileNoticeAction.writingPane, canChoose: true).map(\.actions)
      == [[.keepDraft, .useDisk]])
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
    expectBothAnswers(view)
  }

  try await client.resolveEditorConflict(
    keeping: .draft, of: try #require(client.editorFiles["file-1"]).file)
  #expect(!asks(client))
  #expect(engine.methods.filter { $0 == .fileSave }.count == 4)
}

@MainActor @Test func keepingTheDiskTextClearsTheRecordAndReadsThePageAgain() async throws {
  let engine = ConflictEngine()
  let client = try client(of: engine)

  try await client.resolveEditorConflict(keeping: .disk, of: engine.file)

  #expect(engine.methods == [.fileSave, .fileRead])
  #expect(try #require(engine.requests.first).params["keep"].string == "disk")
  expectDiskTextShown(client, of: engine)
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
    expectDiskTextShown(client, of: engine)
  }
}

/// Without `conflict-choice` in what it offers, an engine reads `keep` over: none is sent.
@MainActor @Test func anEngineThatOffersNoChoiceIsSentNone() async throws {
  for keep in FileConflictChoice.allCases {
    let engine = ConflictEngine()
    let client = try client(of: engine)
    client.lastOffered = [EngineCapability.terminal.rawValue]

    await expectRefused(
      keep, of: engine.file, by: client, saying: ClientPolicy.editorConflictNotTaken)

    #expect(engine.requests.isEmpty)
    #expect(asks(client))
  }
}

@MainActor @Test func anAnswerWithTheConflictStillOpenLeavesTheQuestionAndSaysSo() async throws {
  for keep in FileConflictChoice.allCases {
    let engine = ConflictEngine()
    engine.ignoresKeep = true
    let client = try client(of: engine)

    await expectRefused(
      keep, of: engine.file, by: client, saying: ClientPolicy.editorConflictNotTaken)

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

  expectDiskTextShown(client, of: engine)
  #expect(client.editorFiles["file-1"]?.viewport?.fromLine == 0)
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
  client.panes = [
    Pane(
      paneId: "editor-pane", workspaceId: "workspace-1", name: "main.swift", cwd: "/repo",
      mode: .editor, state: .idle, source: .protocol, confidence: 1, phrase: "editing",
      generation: 1, cols: 80, rows: 24, record: false)
  ]
  (engine.file.conflicted, engine.file.dirty, engine.file.lineCount) = (false, false, 1)

  await client.loadEditorPane("editor-pane")

  expectDiskTextShown(client, of: engine)
  #expect(client.editorFiles["file-1"]?.viewport?.fromLine == 0)
}

@MainActor @Test func theDiskTextKeptOnAnotherDeviceEndsTheQuestionHere() async throws {
  let engine = ConflictEngine()
  let client = try client(of: engine)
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
  expectDiskTextShown(client, of: engine)
}

@MainActor private func type(_ text: String, into client: EngineClient) async {
  let start = TextPosition(line: 0, column: 0)
  client.enqueueEditorEdits(
    fileId: "file-1", edits: [TextEdit(range: TextRange(start: start, end: start), text: text)])
  await client.settleEditorWrites("file-1")
}

@MainActor private func diskChoiceWhoseReadFails() async throws -> (ConflictEngine, EngineClient) {
  let engine = ConflictEngine()
  let client = try client(of: engine)
  engine.refusedReads = 1

  try await client.resolveEditorConflict(keeping: .disk, of: engine.file)
  // Whoever asked may be gone with the question, so the client says what was not read.
  #expect(client.problem?.isEmpty == false)
  return (engine, client)
}

/// The choice was taken and the read after it was refused, so the page on screen is still the
/// draft. A key typed on it is refused and held, never put in the disk text: the person discards
/// it, which reads that text, and the next one is taken.
@MainActor @Test func aDiskChoiceWhoseReadFailsLetsNoKeyIntoTheDiskText() async throws {
  let (engine, client) = try await diskChoiceWhoseReadFails()
  #expect(!asks(client))
  #expect(client.editorFiles["file-1"]?.viewport?.lines.first?.text == engine.draftText)

  await type("z", into: client)
  #expect(engine.draftText == "draft")
  #expect(client.editorFiles["file-1"]?.refusal != nil)
  try await client.discardRefusedEditorEdits("file-1")
  #expect(client.editorFiles["file-1"]?.viewport?.lines.first?.text == engine.diskText)

  await type("y", into: client)
  await client.editorRefreshTasks["file-1"]?.value
  #expect(engine.draftText == "ydraft")
}

@MainActor @Test func aDiskChoiceWhoseReadFailsSchedulesAReload() async throws {
  let (engine, client) = try await diskChoiceWhoseReadFails()
  let reload = try #require(client.editorRefreshTasks["file-1"])
  await reload.value

  expectDiskTextShown(client, of: engine)
  #expect(client.editorFiles["file-1"]?.file.revision == engine.file.revision)
}

/// A connection lost after a write was done sends it again, and the answer is the first one,
/// from before the disk changed. The question the newer state asked stays on screen.
@MainActor @Test func anAnswerFromBeforeTheConflictDoesNotEndIt() async throws {
  let engine = ConflictEngine()
  let client = try client(of: engine)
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

/// In the engine in which only a choice ends a conflict, a key changes the draft and nothing
/// else: the question is still asked, with both answers, and no choice is sent for the person.
@MainActor @Test func aKeyTypedInAConflictThatStandsLeavesTheQuestionOnScreen() async throws {
  let engine = ConflictEngine()
  engine.editKeepsConflict = true
  let client = try client(of: engine)

  await type("z", into: client)

  let view = try #require(client.editorFiles["file-1"])
  #expect(asks(client))
  expectBothAnswers(view)
  #expect(engine.methods == [.fileWrite])
}

@MainActor @Test func aChoiceMadeAfterAKeyNamesTheDraftAsItIsThen() async throws {
  for keep in FileConflictChoice.allCases {
    let engine = ConflictEngine()
    engine.editKeepsConflict = true
    let client = try client(of: engine)

    await type("z", into: client)
    try await client.resolveEditorConflict(
      keeping: keep, of: try #require(client.editorFiles["file-1"]).file)

    let sent = try #require(engine.requests.first { $0.method == .fileSave })
    #expect(try sent.params.decoded(FileSaveParams.self).baseRevision == "3")
    #expect(engine.taken == [keep])
    #expect(!asks(client))
  }
}

@MainActor @Test func aChoiceMadeOnTheDraftFromBeforeAKeyIsAskedAgain() async throws {
  for keep in FileConflictChoice.allCases {
    let engine = ConflictEngine()
    engine.editKeepsConflict = true
    let client = try client(of: engine)
    let shown = try #require(client.editorFiles["file-1"]).file

    await type("z", into: client)
    await expectRefused(keep, of: shown, by: client, saying: ClientPolicy.editorConflictChanged)

    #expect(engine.taken.isEmpty)
    #expect(asks(client))
  }
}

@Test func aComparisonNamesTheDraftAndTheDiskTextItShows() {
  var draft = document()
  (draft.revision, draft.diskRevision) = ("5", "3")
  var disk = document()
  (disk.revision, disk.diskRevision) = ("6", "4")
  let pages = (page(of: draft, from: 0, text: "draft"), page(of: disk, from: 0, text: "outside"))

  let shown = FileDocument.comparing(draft: pages.0, disk: pages.1)

  #expect(shown?.revision == "5")
  #expect(shown?.diskRevision == "4")
  #expect(FileDocument.comparing(draft: pages.0, disk: nil) == nil)
  #expect(FileDocument.comparing(draft: nil, disk: pages.1) == nil)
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

    await expectRefused(
      keep, of: engine.file, by: client, saying: ClientFailure.disconnected.localizedDescription)

    #expect(engine.methods == [.fileSave])
    #expect(asks(client))
    #expect(client.editorFiles["file-1"]?.conflict != nil)
  }
}

/// An open conflict as it was shown, and a key typed over it that `fault` leaves with no answer.
@MainActor private func draftWithAHeldKey(
  _ fault: @MainActor (FakeFileEngine) -> Void
) async throws -> (FakeFileEngine, shown: FileDocument) {
  let engine = FakeFileEngine(lines: ["one"])
  try await engine.openWithADraft()
  engine.changeOnDisk(["theirs"])
  engine.client.upsertEditor(engine.document)
  let shown = engine.document
  fault(engine)
  engine.type("?", line: 0, column: 4)
  await engine.client.settleEditorWrites("file-1")
  return (engine, shown)
}

/// A key typed over an open conflict got no answer, and the person keeps their draft: the key is
/// part of it, so it goes out before the choice. While it cannot be sent nothing is chosen.
@MainActor @Test func aKeptDraftHasTheKeyThatGotNoAnswer() async throws {
  let (engine, shown) = try await draftWithAHeldKey {
    $0.unreadableAnswer = ClientFailure.invalidFrame
  }

  await #expect(throws: ClientFailure.self) {
    try await engine.client.resolveEditorConflict(keeping: .draft, of: shown)
  }
  #expect(engine.commands.isEmpty)
  #expect(engine.conflicted)

  engine.unreadableAnswer = nil
  try await engine.client.resolveEditorConflict(keeping: .draft, of: shown)
  #expect(engine.lines == ["one!?"])
  #expect(!engine.conflicted)
  #expect(!engine.client.hasUnacknowledgedEdits("file-1"))
}

/// The same key, and the person takes the disk text: it is never sent, and nothing is left of it.
@MainActor @Test func aDiskChoiceSendsNothingThatIsHeld() async throws {
  let (engine, _) = try await draftWithAHeldKey { $0.unanswered = 1 }
  let sent = engine.writes.count

  try await engine.client.resolveEditorConflict(keeping: .disk, of: engine.document)

  #expect(engine.writes.count == sent)
  #expect(engine.lines == ["theirs"])
  #expect(engine.shown == ["theirs"])
  #expect(!engine.client.hasUnacknowledgedEdits("file-1"))
  #expect(engine.view?.refusal == nil)
}

/// A refused choice lifts its hold: the key it did not send can still reach the file.
@MainActor @Test func aRefusedChoiceLeavesTheHeldKeyToBeSent() async throws {
  let (engine, shown) = try await draftWithAHeldKey { $0.unanswered = 1 }
  engine.changeOnDisk(["theirs again"])

  await #expect(throws: ClientFailure.self) {
    try await engine.client.resolveEditorConflict(keeping: .disk, of: shown)
  }

  #expect(engine.client.editorWriteQueues["file-1"]?.heldForChoice == false)
  #expect(engine.client.hasUnacknowledgedEdits("file-1"))
  try await engine.client.resolveEditorConflict(keeping: .draft, of: engine.document)
  #expect(engine.lines == ["one!?"])
}

/// A frozen engine keeps what it is sent and does it once it goes on: a choice is not asked of it.
@MainActor @Test(arguments: FileConflictChoice.allCases)
func aChoiceMadeWhileTheEngineIsFrozenIsNotTakenLater(keep: FileConflictChoice) async throws {
  let engine = FakeFileEngine(lines: ["one"])
  try await engine.openWithADraft()
  engine.changeOnDisk(["theirs"])
  engine.client.upsertEditor(engine.document)
  engine.freeze()

  await expectRefused(
    keep, of: engine.document, by: engine.client,
    saying: ClientFailure.disconnected.localizedDescription)
  engine.thaw()

  #expect(engine.commands.isEmpty)
  #expect(engine.conflicted)
  #expect(engine.lines == ["one!"])
}

/// A conflict event that arrives after the person chose changes nothing, while a newer conflict
/// on the next disk version is shown.
@MainActor @Test(arguments: FileConflictChoice.allCases)
func aLateConflictEventAfterAChoiceChangesNothing(keep: FileConflictChoice) async throws {
  let engine = ConflictEngine()
  let client = try client(of: engine)

  try await client.resolveEditorConflict(keeping: keep, of: engine.file)
  let settled = try #require(client.editorFiles["file-1"]).file

  try client.applyEditorEvent(.fileConflict, conflict(draftRevision: "2", diskRevision: "2"))
  try client.applyEditorEvent(.fileConflict, conflict(draftRevision: "3", diskRevision: "1"))

  let afterLate = try #require(client.editorFiles["file-1"])
  #expect(!asks(client))
  #expect(afterLate.conflict == nil)
  #expect(afterLate.file.revision == settled.revision)
  #expect(afterLate.file.diskRevision == settled.diskRevision)

  try client.applyEditorEvent(
    .fileConflict, conflict(draftRevision: settled.revision, diskRevision: "3"))

  let afterNew = try #require(client.editorFiles["file-1"])
  #expect(asks(client))
  #expect(afterNew.file.revision == settled.revision)
  #expect(afterNew.file.diskRevision == "3")
  #expect(afterNew.conflict?.diskRevision == "3")
}

@MainActor @Test func aConflictEventFillsConflictWhenTheFileWasAlreadyReadAsConflicted() throws {
  let engine = ConflictEngine()
  let client = EngineClient(socket: "/tmp/editor-conflict.sock")
  client.editorFiles["file-1"] = EditorFileView(
    file: engine.file, viewport: page(of: engine.file, from: 0, text: engine.draftText))
  #expect(asks(client))
  #expect(client.editorFiles["file-1"]?.conflict == nil)

  try client.applyEditorEvent(.fileConflict, conflict(draftRevision: "2", diskRevision: "2"))

  let view = try #require(client.editorFiles["file-1"])
  #expect(asks(client))
  #expect(view.conflict?.draftRevision == "2")
  #expect(view.conflict?.diskRevision == "2")
}

/// Another window settles the conflict with `file.changed_on_disk` alone while this client holds
/// `.conflict`-halted edits: a stale event is ignored, and the current one clears the conflict
/// and releases the held edits.
@MainActor @Test(arguments: FileConflictChoice.allCases)
func aDiskChangeFromAnotherWindowReleasesConflictHaltedEdits(
  keep: FileConflictChoice
) async throws {
  let engine = FakeFileEngine(lines: ["one"])
  try await engine.openWithADraft()
  engine.client.disconnect()
  engine.type("?", line: 0, column: 4)
  engine.changeOnDisk(["theirs"])
  try await engine.connect()
  try engine.client.applyEditorEvent(
    .fileConflict, conflict(draftRevision: "2", diskRevision: "2"))
  #expect(engine.client.editorWriteQueues["file-1"]?.halt == .conflict)
  #expect(engine.view?.file.conflicted == true)

  func diskChange(id: String, diskRevision: String, lines: [UInt32]) throws {
    try engine.client.applyEditorEvent(
      .fileChangedOnDisk,
      .encoded(
        FileChangedOnDiskEvent(
          eventId: id, at: "2026-10-23T12:00:01Z", fileId: "file-1",
          diskRevision: diskRevision, changedLines: lines)))
  }

  try diskChange(id: "stale", diskRevision: "1", lines: [0])
  #expect(engine.view?.file.conflicted == true)
  #expect(engine.view?.conflict != nil)
  #expect(engine.view?.file.diskRevision == "2")
  #expect(engine.client.editorWriteQueues["file-1"]?.halt == .conflict)

  engine.conflicted = false
  if keep == .disk {
    engine.dirty = false
    engine.lines = ["theirs"]
    engine.revision += 1
  }
  try diskChange(id: "settled", diskRevision: "2", lines: keep == .disk ? [0] : [])
  await engine.client.settleEditorWrites("file-1")
  await engine.client.editorRefreshTasks["file-1"]?.value

  #expect(engine.view?.file.conflicted == false)
  #expect(engine.view?.conflict == nil)
  #expect(engine.client.editorWriteQueues["file-1"]?.halt != .conflict)
  if keep == .disk {
    #expect(engine.view?.refusal?.offersDiscard == true)
    #expect(engine.shown == ["one!?"])
  } else {
    #expect(engine.lines == ["one!?"])
    #expect(!engine.client.hasUnacknowledgedEdits("file-1"))
  }
}

@MainActor @Test func staleReadAndWriteRepliesDoNotOverwriteNewerConflictState() async throws {
  let engine = FakeFileEngine(lines: ["one"])
  try await engine.open()
  let stalePage = try engine.page(from: 0, count: 1)
  try await engine.returnToAConflict()
  try engine.client.applyEditorEvent(.fileConflict, conflict(diskRevision: "2"))
  #expect(engine.client.editorWriteQueues["file-1"]?.halt == .conflict)

  engine.client.acceptEditorRead(stalePage, requested: EditorViewportPaging.pageLines)
  #expect(engine.view?.file.conflicted == true)
  #expect(engine.view?.file.diskRevision == "2")
  #expect(engine.view?.conflict != nil)
  #expect(engine.client.editorWriteQueues["file-1"]?.halt == .conflict)

  let conflictedDoc = engine.document
  engine.client.applyFileChangedOnDisk(
    FileChangedOnDiskEvent(
      eventId: "settled", at: "2026-10-23T12:00:01Z", fileId: "file-1",
      diskRevision: "2", changedLines: []))
  #expect(conflictedDoc.predates(try #require(engine.view?.file)))
  engine.client.upsertEditor(conflictedDoc)
  #expect(engine.view?.file.conflicted == false)
  #expect(engine.view?.conflict == nil)
  engine.client.invalidateEditorRefresh("file-1")
}
