import Foundation
import SoyehtProtocol

@testable import SoyehtClient

/// One file as the engine holds it, and the connection to it: what a write, a save and a change
/// on disk do to its revision, the receipt of each key, and requests that fail while it is down.
@MainActor final class FakeFileEngine {
  var lines: [String]
  var revision = 1
  var diskRevision = 1
  var dirty = false
  var conflicted = false
  /// What another program wrote over a draft.
  private(set) var theirs: [String] = []
  var paneOpen = true
  /// The next write is taken, and the connection ends before its answer.
  var losesNextAnswer = false
  var refusal: ClientFailure?
  /// How many of the next writes get no answer in time, on a connection that stays up.
  var unanswered = 0
  /// What the next writes fail with on this side, on a connection that stays up.
  var unreadableAnswer: (any Error)?
  /// The program stands still: it answers nothing, and does what it was sent once it goes on.
  private(set) var frozen = false
  private var sentWhileFrozen: [(RequestMethod, JsonValue)] = []
  /// Undo and redo are done, each step one write; without it they are given an answer that cannot
  /// be read.
  var keepsHistory = false
  private var past: [[String]] = []
  private var undone: [[String]] = []
  /// Runs once, after the next answer of this method is made and before it is given.
  var beforeAnswer: (method: RequestMethod, run: () -> Void)?
  private(set) var closes = 0
  /// Every write asked for: its key, the revision it names and what it types.
  private(set) var writes: [(key: String, base: String, text: String)] = []
  /// Every other request that changes the text: the revision it names and the text it found.
  private(set) var commands: [(method: RequestMethod, base: String, lines: [String])] = []
  private var receipts: [String: JsonValue] = [:]
  let client = EngineClient(socket: "/tmp/editor-reconnect.sock")
  /// The file's path in its folder.
  let path: String
  let pane = Pane(
    paneId: "pane-1", workspaceId: "workspace-1", name: "a.txt", cwd: "/repo", mode: .editor,
    state: .idle, source: .protocol, confidence: 1, phrase: "editing a.txt", generation: 1,
    cols: 80, rows: 24, record: false)

  init(lines: [String], path: String = "src/a.txt") {
    self.lines = lines
    self.path = path
    client.requestStub = { [unowned self] in try self.answer($0, $1) }
    client.lastOffered = [EngineCapability.conflict_choice.rawValue]
  }

  /// A pane that shows "one", whose edits the engine refuses.
  static func refusing(_ kind: ErrorKind, _ words: String) async throws -> FakeFileEngine {
    let engine = FakeFileEngine(lines: ["one"])
    try await engine.open()
    engine.refusal = .remote(kind.rawValue, words)
    return engine
  }

  /// The agent changed the file: the parts of its change that wait for the person, one line each.
  func review(_ hunkIds: [String], at revision: Int) throws {
    let agent = FileAuthor(
      actor: Actor(role: .agent, client: "fixture", paneId: "agent-1"), name: "Worker")
    let hunks = hunkIds.enumerated().map { line, id in
      DiffHunk(
        hunkId: id, oldStart: UInt32(line), oldLines: 1, newStart: UInt32(line), newLines: 1,
        lines: [DiffLine(kind: .added, newLine: UInt32(line), text: id, author: agent)])
    }
    try client.applyEditorEvent(
      .editorReviewRequested,
      .encoded(
        EditorReviewRequestedEvent(
          eventId: "\(revision)", at: "2026-09-12T20:00:09Z", fileId: "file-1",
          revision: "\(revision)", paneId: "agent-1", hunks: hunks)))
  }

  /// The parts of an agent's change that the pane shows.
  var reviewed: [String]? { view?.review?.hunks.map(\.hunkId) }

  var document: FileDocument {
    FileDocument(
      fileId: "file-1", paneId: "pane-1", workspaceId: "workspace-1", path: path,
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
    if method == .fileUndo { undosSent += 1 }
    guard !frozen else {
      sentWhileFrozen.append((method, params))
      client.disconnect()
      throw ClientFailure.requestTimeout(method.rawValue)
    }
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
    case .fileUndo where keepsHistory: return try step(params, from: &past, to: &undone)
    case .fileRedo where keepsHistory: return try step(params, from: &undone, to: &past)
    case .fileFormat, .fileRevert, .fileUndo, .fileRedo, .fileReplace, .fileSearch,
      .editorReviewAccept, .editorReviewReject, .writingFormat, .writingVariantSelect,
      .writingVariantRemove, .projectEntryCreate, .projectEntryRename, .projectEntryDelete,
      .editorReviewComment:
      commands.append((method, params["baseRevision"].string ?? "", lines))
      if method == .fileSearch, dirty {
        throw ClientFailure.remote(
          ErrorKind.stale_version.rawValue, "Project replacement includes a dirty file")
      }
      return .object([:])
    case .fileSave:
      if let keep = params["keep"].string { return try choose(keep, params) }
      commands.append((method, params["baseRevision"].string ?? "", lines))
      dirty = false
      return .object([:])
    case .paneClose:
      closes += 1
      return .object([:])
    default: return .object([:])
    }
  }

  private func step(
    _ params: JsonValue, from: inout [[String]], to: inout [[String]]
  ) throws -> JsonValue {
    let request = try params.decoded(FileUndoParams.self)
    guard request.baseRevision == "\(revision)" else {
      throw ClientFailure.remote(ErrorKind.stale_version.rawValue, "File revision changed")
    }
    guard let text = from.popLast() else {
      return try .encoded(FileUndoResult(file: document, applied: false, changedLines: []))
    }
    to.append(lines)
    (lines, revision, dirty) = (text, revision + 1, true)
    return try .encoded(
      FileUndoResult(
        file: document, applied: true, changedLines: [], cursor: TextPosition(line: 0, column: 0)))
  }

  /// Every undo that left the client, answered or not.
  private(set) var undosSent = 0

  func freeze() { frozen = true }

  /// The program goes on: what was sent to it meanwhile is done, whoever still waits for it.
  func thaw() {
    frozen = false
    // Nobody hears the answers: the connection they are for is over.
    for (method, params) in sentWhileFrozen { _ = try? result(method, params) }
    sentWhileFrozen = []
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
    (past, undone) = (past + [lines], [])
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

  private func choose(_ keep: String, _ params: JsonValue) throws -> JsonValue {
    guard conflicted, params["baseRevision"].string == "\(revision)",
      params["diskRevision"].string == "\(diskRevision)"
    else { throw ClientFailure.remote(ErrorKind.stale_version.rawValue, "Stale choice") }
    commands.append((.fileSave, "\(revision)", lines))
    conflicted = false
    if keep == FileConflictChoice.disk.rawValue {
      lines = theirs
      revision += 1
      dirty = false
    }
    return try .encoded(FileSaveResult(file: document))
  }

  /// The person keeps the draft, shown to them at `revision`.
  func keepDraft(at revision: String) async throws {
    var shown = document
    shown.revision = revision
    try await client.resolveEditorConflict(keeping: .draft, of: shown)
  }

  /// Another program writes the file. With a draft the engine keeps both versions; without one it
  /// takes the new text.
  func changeOnDisk(_ text: [String]) {
    diskRevision += 1
    if dirty {
      theirs = text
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

  func showAsWriting() {
    client.writingDocuments["file-1"] = WritingDocumentView(
      document: WritingDocument(
        file: document, kind: .text, section: .texts, sidecarRevision: "0", font: .sans,
        focusMode: false, fullWidth: false))
  }

  /// A file holding text typed without a connection, which only this app has.
  static func typedOffline() async throws -> FakeFileEngine {
    let engine = FakeFileEngine(lines: ["one"])
    try await engine.open()
    engine.client.disconnect()
    engine.type("!", line: 0, column: 3)
    return engine
  }

  /// Text typed while the answer to its write cannot be read: the edit stays here with no try of
  /// its own, on a connection that stays up.
  func typeWithAnUnreadableAnswer() async {
    unreadableAnswer = ClientFailure.invalidFrame
    type("!", line: 0, column: 3)
    await client.settleEditorWrites("file-1")
  }

  func type(_ text: String, line: UInt32, column: UInt32) {
    let at = TextPosition(line: line, column: column)
    client.enqueueEditorEdits(
      fileId: "file-1", edits: [TextEdit(range: TextRange(start: at, end: at), text: text)])
  }

  /// Pastes as much text as the client keeps, or a part of it, in pieces the engine takes.
  func pasteFull(part: Int = 1) {
    let piece = String(repeating: "x", count: ProtocolLimits.editorEditBytes)
    for _ in 0..<(fullPaste.count / piece.count / part) { type(piece, line: 0, column: 0) }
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
