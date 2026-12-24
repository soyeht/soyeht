import Foundation
import SoyehtProtocol
import Testing

@testable import SoyehtClient

/// One file as the engine holds it, and the connection to it: what a write, a save and a change
/// on disk do to its revision, the receipt of each key, and requests that fail while it is down.
@MainActor private final class FakeFileEngine {
  var lines: [String]
  var revision = 1
  var diskRevision = 1
  var dirty = false
  var conflicted = false
  var paneOpen = true
  /// The next write is taken, and the connection ends before its answer.
  var losesNextAnswer = false
  var refusal: ClientFailure?
  /// How many of the next writes get no answer in time, on a connection that stays up.
  var unanswered = 0
  /// What the next writes fail with on this side, on a connection that stays up.
  var unreadableAnswer: (any Error)?
  /// Runs once, after the next answer of this method is made and before it is given.
  var beforeAnswer: (method: RequestMethod, run: () -> Void)?
  private(set) var closes = 0
  /// Every write asked for: its key, the revision it names and what it types.
  private(set) var writes: [(key: String, base: String, text: String)] = []
  private var receipts: [String: JsonValue] = [:]
  let client = EngineClient(socket: "/tmp/editor-reconnect.sock")
  let pane = Pane(
    paneId: "pane-1", workspaceId: "workspace-1", name: "a.txt", cwd: "/repo", mode: .editor,
    state: .idle, source: .protocol, confidence: 1, phrase: "editing a.txt", generation: 1,
    cols: 80, rows: 24, record: false)

  init(lines: [String]) {
    self.lines = lines
    client.requestStub = { [unowned self] in try self.answer($0, $1) }
  }

  var document: FileDocument {
    FileDocument(
      fileId: "file-1", paneId: "pane-1", workspaceId: "workspace-1", path: "src/a.txt",
      language: .plain_text, revision: "\(revision)", diskRevision: "\(diskRevision)",
      lineCount: UInt32(lines.count), byteCount: "9", dirty: dirty, conflicted: conflicted,
      watching: true)
  }

  func page(from: Int, count: Int) throws -> FileReadResult {
    guard from < lines.count else { throw ClientFailure.remote("invalid_params", "No such line") }
    let read = lines[from..<min(lines.count, from + count)]
    return FileReadResult(
      file: document, source: .buffer, fromLine: UInt32(from), toLine: UInt32(from + read.count),
      lines: zip(read.indices, read).map {
        EditorLine(line: UInt32($0), text: $1, highlights: [])
      })
  }

  private func answer(_ method: RequestMethod, _ params: JsonValue) throws -> JsonValue {
    guard client.connected else { throw ClientFailure.disconnected }
    let result = try result(method, params)
    if let hook = beforeAnswer, hook.method == method {
      beforeAnswer = nil
      hook.run()
    }
    return result
  }

  private func result(_ method: RequestMethod, _ params: JsonValue) throws -> JsonValue {
    switch method {
    case .fileRead:
      return try .encoded(
        page(from: params["fromLine"].int ?? 0, count: params["lineCount"].int ?? 0))
    case .fileWrite: return try write(params)
    case .fileSave:
      dirty = false
      return .object([:])
    case .paneClose:
      closes += 1
      return .object([:])
    default: return .object([:])
    }
  }

  private func write(_ params: JsonValue) throws -> JsonValue {
    let request = try params.decoded(FileWriteParams.self)
    writes.append(
      (request.idempotencyKey, request.baseRevision, request.edits.map(\.text).joined()))
    if unanswered > 0 {
      unanswered -= 1
      throw ClientFailure.requestTimeout(RequestMethod.fileWrite.rawValue)
    }
    if let unreadableAnswer { throw unreadableAnswer }
    if let receipt = receipts[request.idempotencyKey] { return receipt }
    if let refusal { throw refusal }
    guard request.baseRevision == "\(revision)" else {
      throw ClientFailure.remote(ErrorKind.stale_version.rawValue, "File revision changed")
    }
    lines = try page(from: 0, count: lines.count).applying(request.edits).lines.map(\.text)
    revision += 1
    (dirty, conflicted) = (true, false)
    let result = try JsonValue.encoded(FileWriteResult(file: document, changedLines: []))
    receipts[request.idempotencyKey] = result
    if losesNextAnswer {
      losesNextAnswer = false
      client.disconnect()
      throw ClientFailure.disconnected
    }
    return result
  }

  /// Another program writes the file. With a draft the engine keeps both versions; without one it
  /// takes the new text.
  func changeOnDisk(_ text: [String]) {
    diskRevision += 1
    if dirty {
      conflicted = true
    } else {
      lines = text
      revision += 1
    }
  }

  /// The steps of a session after the greeting: the snapshot, then the connection is up.
  func connect() async throws {
    let files = paneOpen ? [try JsonValue.encoded(document)] : []
    client.panes = paneOpen ? [pane] : []
    client.connectionActor = Actor(role: .human_local, client: "test")
    try client.applyEditorSnapshot(["files": files], panes: client.panes)
    try await client.settleConnection(followsEveryTerminal: false)
    await client.settleEditorWrites("file-1")
  }

  /// A connected client that holds the page from `line`.
  func open(from line: UInt32 = 0) async throws {
    try await connect()
    _ = try await client.readEditorFile(fileId: "file-1", fromLine: line, lineCount: 100)
  }

  /// The same, with one edit the engine has.
  func openWithADraft() async throws {
    try await open()
    type("!", line: 0, column: 3)
    await client.settleEditorWrites("file-1")
  }

  func type(_ text: String, line: UInt32, column: UInt32) {
    let at = TextPosition(line: line, column: column)
    client.enqueueEditorEdits(
      fileId: "file-1", edits: [TextEdit(range: TextRange(start: at, end: at), text: text)])
  }

  /// A draft the engine has, then text typed without a connection while another program writes
  /// the file.
  func returnToAConflict() async throws {
    type("!", line: 0, column: 3)
    await client.settleEditorWrites("file-1")
    client.disconnect()
    type("?", line: 0, column: 4)
    changeOnDisk(["theirs"])
    try await connect()
  }

  /// The same without a draft: the text that was typed on is gone.
  func returnToARefusal() async throws {
    client.disconnect()
    type("!", line: 0, column: 3)
    changeOnDisk(["theirs"])
    try await connect()
  }

  var view: EditorFileView? { client.editorFiles["file-1"] }
  var shown: [String] { view?.viewport?.lines.map(\.text) ?? [] }
  /// Why the pane says it takes no keystroke.
  var pauseText: String? { view.flatMap(client.editorPauseText) }
  /// As much text as the client keeps for one file.
  let fullPaste = String(repeating: "x", count: ClientPolicy.capsEditorUnsentBytes)
}

@MainActor @Test func whatIsTypedWithoutAConnectionReachesTheFileWhenItReturns() async throws {
  let engine = FakeFileEngine(lines: ["one", "two"])
  try await engine.open()
  #expect(engine.view?.headerStatus == .saved)
  #expect(engine.client.editorConnectionNotice == nil)
  engine.client.disconnect()

  engine.type("!", line: 0, column: 3)
  engine.type("?", line: 0, column: 4)
  engine.type("\n", line: 0, column: 5)
  engine.type("x", line: 1, column: 0)

  #expect(engine.shown == ["one!?", "x", "two"])
  #expect(engine.view?.viewport?.toLine == 3)
  #expect(engine.view?.headerStatus == .unsaved)
  #expect(engine.view?.takesEdits == true)
  #expect(engine.client.editorConnectionNotice == ClientPolicy.editorNotConnected)
  #expect(engine.client.problem == nil)

  try await engine.connect()

  #expect(engine.lines == ["one!?", "x", "two"])
  // Typed one after the other, they are one request, on the revision they were typed on.
  #expect(engine.writes.map(\.text) == ["!?\n", "x"])
  #expect(engine.writes.map(\.base) == ["1", "2"])
  #expect(engine.shown == engine.lines)
  #expect(engine.client.problem == nil)
}

@MainActor @Test func anEditWhoseAnswerWasLostIsSentAgainAndMadeOnce() async throws {
  let engine = FakeFileEngine(lines: ["one"])
  try await engine.open()
  engine.losesNextAnswer = true
  engine.type("!", line: 0, column: 3)
  engine.type("?", line: 0, column: 4)
  await engine.client.settleEditorWrites("file-1")
  #expect(!engine.client.connected)
  #expect(engine.shown == ["one!?"])
  #expect(engine.view?.headerStatus == .unsaved)
  // The status bar says it: an alert would say it again.
  #expect(engine.client.editorConnectionNotice == ClientPolicy.editorNotConnected)
  #expect(engine.client.problem == nil)

  try await engine.connect()

  #expect(engine.client.problem == nil)
  #expect(engine.lines == ["one!?"])
  #expect(engine.writes.map(\.text) == ["!", "!", "?"])
  #expect(engine.writes.first?.key == engine.writes.dropFirst().first?.key)
  #expect(engine.writes.map(\.base) == ["1", "1", "2"])
}

@MainActor @Test func anEditWithNoAnswerInTimeIsSentAgainOnTheSameConnection() async throws {
  let engine = FakeFileEngine(lines: ["one"])
  try await engine.open()
  engine.unanswered = 1
  engine.type("!", line: 0, column: 3)
  // Who waits for the edits is not held until the engine answers.
  await engine.client.settleEditorWrites("file-1")
  #expect(engine.lines == ["one"])
  #expect(engine.shown == ["one!"])
  #expect(await settle { engine.lines == ["one!"] })
  #expect(engine.writes.map(\.text) == ["!", "!"])
  #expect(engine.writes.first?.key == engine.writes.dropFirst().first?.key)
  #expect(engine.client.problem == nil)
}

@MainActor @Test func aFailureOnThisSideHoldsTheEditsOnlyUntilTheNextKeystroke() async throws {
  let engine = FakeFileEngine(lines: ["one"])
  try await engine.open()
  engine.unreadableAnswer = ClientFailure.invalidFrame
  engine.type("!", line: 0, column: 3)
  await engine.client.settleEditorWrites("file-1")
  #expect(engine.client.problem == ClientFailure.invalidFrame.localizedDescription)
  #expect(engine.view?.headerStatus == .unsaved)
  #expect(engine.view?.takesEdits == true)
  // The connection is up: what cannot be done now is not blamed on it.
  await #expect {
    try await engine.client.saveEditorFile("file-1")
  } throws: {
    $0.localizedDescription == ClientPolicy.editorEditsHeld
  }
  // The same failure is told once, not for each key.
  engine.client.problem = nil
  engine.type("?", line: 0, column: 4)
  await engine.client.settleEditorWrites("file-1")
  #expect(engine.client.problem == nil)

  engine.unreadableAnswer = nil
  engine.type(".", line: 0, column: 5)
  await engine.client.settleEditorWrites("file-1")
  #expect(engine.lines == ["one!?."])
  #expect(Set(engine.writes.prefix(3).map(\.key)).count == 1)
}

/// Without another keystroke, what the person asks for sends them: a save, and a close.
@MainActor @Test func aSaveAndACloseSendWhatGotNoAnswerOnAConnectionThatIsUp() async throws {
  let engine = FakeFileEngine(lines: ["one"])
  let client = engine.client
  try await engine.open()
  engine.unreadableAnswer = ClientFailure.invalidFrame
  engine.type("!", line: 0, column: 3)
  await client.settleEditorWrites("file-1")
  #expect(engine.writes.count == 1)

  // Once for each press. Nothing was refused, so the close offers no discard.
  await #expect(throws: ClientFailure.self) { try await client.saveEditorFile("file-1") }
  #expect(engine.writes.count == 2)
  await client.closePaneSavingEdits("pane-1")
  #expect(engine.writes.count == 3)
  #expect(client.problem == "a.txt: \(ClientPolicy.editorEditsCloseAgain)")
  #expect(engine.closes == 0)
  #expect(engine.shown == ["one!"])

  engine.unreadableAnswer = nil
  try await client.saveEditorFile("file-1")
  #expect(engine.lines == ["one!"])
  #expect(engine.view?.headerStatus == .saved)

  engine.unreadableAnswer = ClientFailure.invalidFrame
  engine.type("?", line: 0, column: 4)
  await client.settleEditorWrites("file-1")
  engine.unreadableAnswer = nil
  await client.closePaneSavingEdits("pane-1")
  #expect(engine.lines == ["one!?"])
  #expect(engine.closes == 1)
}

/// A full pane takes no keystroke, so nothing would send the edits again: they go by themselves.
@MainActor @Test func aFullPaneWhoseAnswerCannotBeReadComesBackByItself() async throws {
  let engine = FakeFileEngine(lines: ["one"])
  try await engine.open()
  engine.unreadableAnswer = ClientFailure.invalidFrame
  engine.type(engine.fullPaste, line: 0, column: 0)
  await engine.client.settleEditorWrites("file-1")
  #expect(engine.view?.takesEdits == false)
  #expect(engine.pauseText == ClientPolicy.editorEditsFullSending)
  #expect(engine.client.problem == ClientFailure.invalidFrame.localizedDescription)
  engine.client.problem = nil
  await #expect(throws: ClientFailure.self) {
    try await engine.client.saveEditorFile("file-1")
  }

  engine.unreadableAnswer = nil
  #expect(await settle { engine.view?.takesEdits == true })
  #expect(engine.lines == [engine.fullPaste + "one"])
  #expect(engine.pauseText == nil)
  #expect(engine.client.problem == nil)
}

/// What a full pane says ends the pause is what ends it.
@MainActor @Test func aFullPaneSaysWhatItWaitsFor() async throws {
  let engine = FakeFileEngine(lines: ["one"])
  try await engine.openWithADraft()
  engine.type(engine.fullPaste, line: 0, column: 0)
  #expect(engine.pauseText == ClientPolicy.editorEditsFullSending)
  await engine.client.settleEditorWrites("file-1")
  #expect(engine.pauseText == nil)

  engine.client.disconnect()
  engine.type(engine.fullPaste, line: 0, column: 0)
  #expect(engine.pauseText == ClientPolicy.editorEditsFull)
  engine.changeOnDisk(["theirs"])
  try await engine.connect()
  #expect(engine.view?.takesEdits == false)
  #expect(engine.pauseText == ClientPolicy.editorEditsFullConflict)
  await engine.client.closePaneSavingEdits("pane-1")
  #expect(engine.client.problem == "a.txt: \(ClientPolicy.editorEditsCloseAgain)")

  try await engine.client.keepEditorDraft(
    fileId: "file-1", baseRevision: engine.document.revision)
  #expect(engine.view?.takesEdits == true)
  #expect(engine.lines == [engine.fullPaste + engine.fullPaste + "one!"])
}

@MainActor @Test func typingStopsWhenAsMuchWaitsAsTheClientKeepsAndNothingIsDropped() async throws {
  let engine = FakeFileEngine(lines: ["one"])
  try await engine.open()
  engine.client.disconnect()
  let paste = String(engine.fullPaste.prefix(ClientPolicy.capsEditorUnsentBytes / 2))
  engine.type(paste, line: 0, column: 0)
  #expect(engine.view?.takesEdits == true)
  engine.type(paste, line: 0, column: 0)
  #expect(engine.view?.takesEdits == false)
  #expect(engine.view?.headerStatus == .notSaved)
  #expect(engine.view?.refusal == .full)
  #expect(engine.shown == [paste + paste + "one"])
  // Nothing was refused, so there is nothing to discard or to try again: the connection ends it.
  engine.client.askToDiscardRefusedEdits(in: "file-1")
  #expect(engine.view?.asksToDiscard == false)
  #expect(engine.client.problem == nil)

  try await engine.connect()
  #expect(engine.lines == [paste + paste + "one"])
  #expect(engine.view?.takesEdits == true)
  #expect(engine.view?.refusal == nil)
  engine.type("!", line: 0, column: 0)
  await engine.client.settleEditorWrites("file-1")
  #expect(engine.lines.first?.hasPrefix("!x") == true)
}

@MainActor @Test func aWritingPaneAlsoStopsAtWhatTheClientKeeps() async throws {
  let engine = FakeFileEngine(lines: ["one"])
  try await engine.open()
  engine.client.panes[0].mode = .writing
  engine.client.disconnect()
  engine.type(engine.fullPaste, line: 0, column: 0)
  // It has no line of its own for the reason, so the person is told.
  #expect(engine.view?.takesEdits == false)
  #expect(engine.client.problem == ClientPolicy.editorEditsFull)
  try await engine.connect()
  #expect(engine.view?.takesEdits == true)
  #expect(engine.lines.first?.hasSuffix("xone") == true)
}

/// The person scrolls on while they type: the page they typed in stays until the engine has the
/// edit, because if it is refused that page is where they find it.
@MainActor @Test func whatIsTypedAtTheEdgeOfAPageStaysInReachWhenItIsRefused() async throws {
  let engine = FakeFileEngine(lines: (0..<500).map { "line \($0)" })
  try await engine.open()
  engine.beforeAnswer = (
    .fileRead,
    {
      engine.type("mine\nalso mine\n", line: 99, column: 0)
      engine.changeOnDisk((0..<500).map { "new \($0)" })
    }
  )
  try await engine.client.loadEditorViewport(fileId: "file-1", fromLine: 100)
  await engine.client.settleEditorWrites("file-1")

  #expect(engine.view?.takesEdits == false)
  // Scrolling asks for the next page, which would be of another text.
  try await engine.client.loadEditorViewport(fileId: "file-1", fromLine: 100)
  #expect(engine.view?.viewport?.fromLine == 0)
  #expect(engine.shown.suffix(3) == ["mine", "also mine", "line 99"])
}

/// A read that has the edit already comes before the answer to it: made in that page again, the
/// edit would be there twice.
@MainActor @Test func aReadNewerThanTheEditOnItsWayDoesNotMakeItTwice() async throws {
  let engine = FakeFileEngine(lines: ["one"])
  try await engine.open()
  engine.beforeAnswer = (
    .fileWrite,
    {
      #expect(engine.revision == 2)
      do { engine.client.acceptEditorRead(try engine.page(from: 0, count: 1)) } catch {
        Issue.record(error)
      }
      #expect(engine.shown == ["one"])
    }
  )
  engine.type("!", line: 0, column: 3)
  await engine.client.settleEditorWrites("file-1")
  #expect(await settle { engine.shown == ["one!"] })
  engine.type("?", line: 0, column: 4)
  await engine.client.settleEditorWrites("file-1")
  #expect(engine.lines == ["one!?"])
  #expect(engine.view?.refusal == nil)
}

@MainActor @Test func theDiscardAsksOnceAndOnlyItsButtonDiscards() async throws {
  let engine = FakeFileEngine(lines: ["one"])
  try await engine.open()
  engine.client.askToDiscardRefusedEdits(in: "file-1")
  #expect(engine.view?.asksToDiscard == false)
  try await engine.returnToARefusal()

  // An answer to a question nobody asked discards nothing.
  engine.client.answerDiscardQuestion(in: "file-1", discards: true)
  engine.client.askToDiscardRefusedEdits(in: "file-1")
  #expect(engine.view?.asksToDiscard == true)
  #expect(engine.shown == ["one!"])
  engine.client.answerDiscardQuestion(in: "file-1", discards: false)
  #expect(engine.view?.asksToDiscard == false)
  #expect(await !settle(within: .milliseconds(100)) { engine.shown != ["one!"] })

  // Without a connection there is no text to load, so nothing is given up, and that is said.
  engine.client.disconnect()
  #expect(engine.client.problem == nil)
  engine.client.askToDiscardRefusedEdits(in: "file-1")
  engine.client.answerDiscardQuestion(in: "file-1", discards: true)
  #expect(await settle { engine.client.problem == ClientPolicy.editorDiscardFailed })
  #expect(engine.shown == ["one!"])
  #expect(engine.view?.takesEdits == false)
  engine.client.problem = nil
  try await engine.connect()

  engine.client.askToDiscardRefusedEdits(in: "file-1")
  engine.client.answerDiscardQuestion(in: "file-1", discards: true)
  #expect(await settle { engine.shown == ["theirs"] })
  #expect(engine.view?.takesEdits == true)
}

@MainActor @Test func typingGoesOnAfterAReconnectionThatHadNothingToSend() async throws {
  let engine = FakeFileEngine(lines: ["one"])
  try await engine.openWithADraft()
  // The engine has the edit, and the page was not read again yet.
  engine.client.disconnect()
  #expect(engine.shown == ["one!"])
  try await engine.connect()
  engine.type("?", line: 0, column: 4)
  await engine.client.settleEditorWrites("file-1")
  #expect(engine.lines == ["one!?"])
}

@MainActor @Test func nothingWaitsForTheEditsWhileThereIsNoConnection() async throws {
  let engine = FakeFileEngine(lines: (0..<500).map { "line \($0)" })
  try await engine.open()
  engine.client.disconnect()
  engine.type("!", line: 0, column: 0)
  #expect(engine.client.editorWriteTasks.isEmpty)
  await engine.client.settleEditorWrites("file-1")
  // What needs the engine's answer gets an end that says so, and the page stays.
  await #expect(throws: ClientFailure.self) {
    try await engine.client.loadEditorViewport(fileId: "file-1", fromLine: 300)
  }
  await #expect(throws: ClientFailure.self) { try await engine.client.saveEditorFile("file-1") }
  await engine.client.loadEditorPane("pane-1")
  #expect(engine.shown.first == "!line 0")
  #expect(engine.client.editorPaneLoad("pane-1") == .ready)
}

@MainActor @Test func aReconnectionKeepsThePageSoTheViewIsNotMadeAgain() async throws {
  let engine = FakeFileEngine(lines: (0..<500).map { "line \($0)" })
  try await engine.open(from: 200)
  engine.client.selectedPaneId = nil
  engine.client.disconnect()
  #expect(engine.client.editorPaneLoad("pane-1") == .ready)

  engine.client.panes = [engine.pane]
  try engine.client.applyEditorSnapshot(
    ["files": [.encoded(engine.document)]], panes: [engine.pane])

  // The moment the text view used to be taken off the screen.
  #expect(engine.client.editorPaneLoad("pane-1") == .ready)
  #expect(engine.view?.viewport?.fromLine == 200)
  #expect(engine.view?.viewportRequestedLines == 100)
  #expect(engine.shown.first == "line 200")
}

@MainActor @Test func aFileThatChangedWithNothingTypedIsReadAgainWhereItWas() async throws {
  let engine = FakeFileEngine(lines: (0..<500).map { "line \($0)" })
  try await engine.open(from: 200)
  engine.client.disconnect()
  engine.changeOnDisk((0..<500).map { "new \($0)" })
  try await engine.connect()
  #expect(engine.shown.first == "new 200")
  #expect(engine.view?.headerStatus == .saved)

  // Too short for the page: its last lines are read instead of keeping text that is gone.
  engine.client.disconnect()
  engine.changeOnDisk((0..<150).map { "short \($0)" })
  try await engine.connect()
  #expect(engine.shown.first == "short 50")
  #expect(engine.shown.last == "short 149")
}

@MainActor @Test func aDiskChangeUnderADraftWaitsForThePersonsChoice() async throws {
  let engine = FakeFileEngine(lines: ["one"])
  try await engine.open()
  try await engine.returnToAConflict()

  // Sent now, the edit would answer the conflict before the person saw it.
  #expect(engine.writes.map(\.text) == ["!"])
  #expect(engine.conflicted)
  #expect(engine.view?.headerStatus == .conflict)
  // The conflict has its own line, which compares the versions: there is nothing to try again.
  #expect(engine.view?.refusal == nil)
  engine.client.retryRefusedEditorEdits("file-1")
  #expect(engine.shown == ["one!?"])
  #expect(try await engine.client.previewEditorDraft("file-1").lines.map(\.text) == ["one!?"])
  #expect(
    engine.client.closeConfirmation(forPane: "pane-1")?.message
      == ClientPolicy.editorEditsLostOnClose)

  try await engine.client.keepEditorDraft(
    fileId: "file-1", baseRevision: engine.document.revision)

  #expect(engine.lines == ["one!?"])
  #expect(!engine.conflicted)
  #expect(engine.view?.file.conflicted == false)
}

@MainActor @Test func aConflictAnotherClientSettledNoLongerHoldsTheEdits() async throws {
  let engine = FakeFileEngine(lines: ["one"])
  try await engine.open()
  try await engine.returnToAConflict()
  #expect(engine.view?.headerStatus == .conflict)

  (engine.conflicted, engine.dirty) = (false, false)
  engine.client.upsertEditor(engine.document)
  await engine.client.settleEditorWrites("file-1")

  #expect(engine.lines == ["one!?"])
}

@MainActor @Test func anEditTheEngineRefusesStaysUntilThePersonDiscardsIt() async throws {
  let engine = FakeFileEngine(lines: ["one"])
  try await engine.open()
  try await engine.returnToARefusal()

  let refused = { @MainActor in
    #expect(engine.shown == ["one!"])
    #expect(engine.view?.headerStatus == .notSaved)
    #expect(engine.view?.takesEdits == false)
    #expect(engine.view?.refusal?.text.hasPrefix(ClientPolicy.editorEditsStale) == true)
    #expect(engine.view?.refusal?.offersRetry == false)
    #expect(engine.lines == ["theirs"])
  }
  refused()
  engine.client.retryRefusedEditorEdits("file-1")
  #expect(engine.writes.count == 1)
  // Neither another tab, a read, another page, an undo nor another connection discards it.
  engine.client.select(nil)
  engine.client.select("pane-1")
  await engine.client.loadEditorPane("pane-1")
  try await engine.client.loadEditorViewport(fileId: "file-1", fromLine: 0)
  await #expect(throws: ClientFailure.self) {
    try await engine.client.replayEditorHistory("file-1", direction: .undo)
  }
  engine.client.disconnect()
  await #expect(throws: ClientFailure.self) {
    try await engine.client.discardRefusedEditorEdits("file-1")
  }
  try await engine.connect()
  refused()
  #expect(engine.client.problem == nil)

  try await engine.client.discardRefusedEditorEdits("file-1")

  #expect(engine.shown == ["theirs"])
  // The view draws the page again even where the revision did not move.
  #expect(engine.view?.textDiscards == 1)
  #expect(engine.view?.headerStatus == .saved)
  #expect(engine.view?.takesEdits == true)
  engine.type("!", line: 0, column: 6)
  await engine.client.settleEditorWrites("file-1")
  #expect(engine.lines == ["theirs!"])
}

@MainActor @Test func aRefusalThatIsNotAChangedFileSaysWhatTheEngineSaid() async throws {
  let engine = FakeFileEngine(lines: ["one"])
  try await engine.open()
  engine.refusal = .remote("invalid_params", "Edited file exceeds the editor size limit")
  engine.type("!", line: 0, column: 3)
  await engine.client.settleEditorWrites("file-1")
  #expect(
    engine.view?.refusal?.text
      == "Edited file exceeds the editor size limit \(ClientPolicy.editorEditsPausedRetry)")
  #expect(engine.shown == ["one!"])
  #expect(engine.client.problem == nil)
}

@MainActor @Test func aFullDiskLeavesTheEditsToBeTriedAgain() async throws {
  let engine = FakeFileEngine(lines: ["one"])
  try await engine.open()
  engine.refusal = .remote(ErrorKind.disk_full.rawValue, "The disk is full")
  engine.type("!", line: 0, column: 3)
  engine.type("?", line: 0, column: 4)
  await engine.client.settleEditorWrites("file-1")
  #expect(
    engine.view?.refusal?.text == "The disk is full \(ClientPolicy.editorEditsPausedRetry)")
  #expect(engine.view?.refusal?.offersRetry == true)
  #expect(engine.client.filesWithUnsentEdits.map(\.fileId) == ["file-1"])
  #expect(engine.writes.map(\.text) == ["!"])

  // Refused again: one more request for the one press, and the pane says the new words.
  engine.refusal = .remote(ErrorKind.internal_error.rawValue, "Engine failed")
  engine.client.retryRefusedEditorEdits("file-1")
  await engine.client.settleEditorWrites("file-1")
  #expect(engine.writes.map(\.text) == ["!", "!"])
  #expect(engine.view?.refusal?.text.hasPrefix("Engine failed") == true)
  #expect(engine.view?.takesEdits == false)
  #expect(engine.shown == ["one!?"])

  engine.refusal = nil
  engine.client.retryRefusedEditorEdits("file-1")
  await engine.client.settleEditorWrites("file-1")
  #expect(engine.lines == ["one!?"])
  #expect(engine.writes.map(\.text) == ["!", "!", "!", "?"])
  #expect(engine.view?.refusal == nil)
  #expect(engine.client.filesWithUnsentEdits.isEmpty)
  #expect(engine.client.problem == nil)
}

@MainActor @Test func onlyAnAnswerOfTheEngineIsARefusal() {
  #expect(EditorEditRefusal(ClientFailure.disconnected) == nil)
  #expect(EditorEditRefusal(ClientFailure.requestTimeout("file.write")) == nil)
  #expect(EditorEditRefusal(ClientFailure.invalidFrame) == nil)
  let gone = EditorEditRefusal(ClientFailure.remote(ErrorKind.not_found.rawValue, "No such file"))
  #expect(gone?.offersRetry == false)
  #expect(gone?.text == "No such file \(ClientPolicy.editorEditsPaused)")
}

@MainActor @Test func aPaneWithTextThatIsOnlyHereClosesOnlyWhenThePersonWasAsked() async throws {
  let engine = FakeFileEngine(lines: ["one"])
  let client = engine.client
  try await engine.open()
  client.disconnect()
  engine.type("!", line: 0, column: 3)

  // Without the engine nothing closes, and the edit stays for the next connection.
  await client.closePaneSavingEdits("pane-1")
  #expect(client.problem == "a.txt: \(ClientPolicy.editorEditsCloseOffline)")
  client.problem = nil
  #expect(client.hasUnacknowledgedEdits("file-1"))

  // The person chose to close while nothing was refused, so nobody asked them.
  let unasked = client.closeConfirmation(forPane: "pane-1")
  engine.changeOnDisk(["theirs"])
  try await engine.connect()
  for answered in [unasked, .runningPane] {
    await client.closePaneSavingEdits("pane-1", answered: answered)
    #expect(client.problem == "a.txt: \(ClientPolicy.editorEditsCloseHeld)")
    #expect(engine.closes == 0)
    #expect(engine.shown == ["one!"])
  }
  client.problem = nil
  let question = try #require(client.closeConfirmation(forPane: "pane-1"))
  #expect(
    question
      == CloseConfirmation(
        title: "Close a.txt?", message: ClientPolicy.editorEditsLostOnClose,
        losingEditsIn: ["file-1"]))
  client.upsertWorkspace(
    Workspace(
      workspaceId: "workspace-1", name: "repo", path: "/repo",
      layout: .object([:])))
  #expect(
    client.closeConfirmation(forWorkspace: "workspace-1")?.message
      .hasPrefix("a.txt: \(ClientPolicy.editorEditsLostOnClose)") == true)

  #expect(await !client.closeWorkspaceReportingFailure("workspace-1"))
  #expect(client.problem == "a.txt: \(ClientPolicy.editorEditsCloseHeld)")
  client.problem = nil

  await client.closePaneSavingEdits("pane-1", answered: question)
  #expect(engine.closes == 1)
  client.discardEditorPane("pane-1")
  #expect(client.problem == nil)
  #expect(!client.hasUnacknowledgedEdits("file-1"))
}

@MainActor @Test func aPaneThatClosedMeanwhileTellsThePersonWhatWasLost() async throws {
  let engine = FakeFileEngine(lines: ["one"])
  try await engine.open()
  engine.client.disconnect()
  engine.type("!", line: 0, column: 3)
  engine.paneOpen = false
  try await engine.connect()
  #expect(engine.client.problem == "\(ClientPolicy.editorEditsLostWithPane) src/a.txt")
}

@MainActor @Test func theHeaderSaysSavedOnlyOnceTheEngineHasTheEdit() async throws {
  let engine = FakeFileEngine(lines: ["one"])
  try await engine.open()
  engine.type("!", line: 0, column: 3)
  #expect(engine.writes.isEmpty)
  #expect(engine.view?.headerStatus == .unsaved)
  // A save of the text before the edit is not a save of the edit.
  engine.client.upsertEditor(engine.document)
  #expect(engine.view?.headerStatus == .unsaved)
  await engine.client.settleEditorWrites("file-1")
  engine.dirty = false
  engine.client.upsertEditor(engine.document)
  #expect(engine.view?.headerStatus == .saved)
}

@MainActor @Test func theDiscardShowsTheCurrentTextWhereTheViewWas() async throws {
  let engine = FakeFileEngine(lines: (0..<500).map { "line \($0)" })
  try await engine.open(from: 200)
  engine.client.disconnect()
  engine.type("!", line: 210, column: 0)
  engine.changeOnDisk((0..<500).map { "new \($0)" })
  try await engine.connect()
  #expect(engine.view?.takesEdits == false)
  try await engine.client.discardRefusedEditorEdits("file-1")
  #expect(engine.view?.viewport?.fromLine == 200)
  #expect(engine.shown.first == "new 200")
}

private func edit(
  _ from: (UInt32, UInt32), _ to: (UInt32, UInt32), _ text: String
) -> TextEdit {
  TextEdit(
    range: TextRange(
      start: TextPosition(line: from.0, column: from.1), end: TextPosition(line: to.0, column: to.1)
    ), text: text)
}

@MainActor @Test func aPageShowsTheEditsMadeInIt() async throws {
  let engine = FakeFileEngine(lines: ["a", "bcd", "efg\r", "h"])
  let page = try engine.page(from: 1, count: 2)
  func made(_ edits: TextEdit...) -> (text: [String], from: UInt32, total: UInt32) {
    let page = page.applying(edits)
    #expect(page.lines.map(\.line) == Array(page.fromLine..<page.toLine))
    return (page.lines.map(\.text), page.fromLine, page.file.lineCount)
  }
  #expect(made(edit((1, 1), (1, 2), "XY")).text == ["bXYd", "efg\r"])
  #expect(made(edit((1, 1), (1, 1), "\r\n")) == (["b\r", "cd", "efg\r"], 1, 5))
  #expect(made(edit((1, 2), (2, 1), "")) == (["bcfg\r"], 1, 3))
  #expect(made(edit((1, 0), (1, 0), "1"), edit((2, 0), (2, 0), "2")).text == ["1bcd", "2efg\r"])
  // Above the page the same lines get other numbers; below it only the file grows.
  #expect(made(edit((0, 1), (0, 1), "\n")) == (["bcd", "efg\r"], 2, 5))
  #expect(made(edit((3, 0), (3, 0), "\n")) == (["bcd", "efg\r"], 1, 5))
}

@MainActor @Test func aPageThatHasNotEveryLineOfAnEditIsNotTaken() async throws {
  let page = try FakeFileEngine(lines: ["a", "bcd", "efg", "h"]).page(from: 1, count: 2)
  let (above, below) = (edit((0, 0), (0, 0), "1"), edit((3, 0), (3, 0), "2"))
  for outside in [above, below] {
    #expect(page.applying([outside], allInside: true) == nil)
    #expect(page.applying([outside], allInside: false)?.lines.map(\.text) == ["bcd", "efg"])
  }
  for across in [edit((0, 1), (1, 1), ""), edit((2, 1), (3, 0), "")] {
    #expect(page.applying([across], allInside: false) == nil)
  }
  #expect(
    page.applying([edit((1, 3), (2, 0), "")], allInside: true)?.lines.map(\.text) == ["bcdefg"])
}
