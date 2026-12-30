import Foundation
import SoyehtProtocol
import Testing

@testable import SoyehtClient

private func queue(typed: String...) -> EditorWriteQueue {
  var queue = EditorWriteQueue(base: "1", seenDiskRevision: "1")
  let start = TextPosition(line: 0, column: 0)
  for text in typed {
    queue.append(
      [TextEdit(range: TextRange(start: start, end: start), text: text)], base: "1",
      seenDiskRevision: "1")
  }
  return queue
}

/// Each try sends everything that waits, so while no answer can be read they come further apart,
/// and an edit the engine takes starts the waits over.
@Test func theTriesOfAFullPaneComeFurtherApartUntilOneIsTaken() {
  var queue = queue(typed: "a", "b")
  func wait() -> Duration? {
    defer { queue.retryWaits = false }
    return queue.takeRetry(afterNoAnswer: false)
  }
  #expect((0..<7).compactMap { _ in wait()?.seconds } == [1, 2, 4, 8, 16, 30, 30])
  // No answer in time: the request was the wait, and this one is always the same.
  #expect(queue.takeRetry(afterNoAnswer: true) == .milliseconds(ClientPolicy.editorSaveRetryMs))
  queue.retryWaits = false
  #expect(wait() == .seconds(30))

  queue.sending()
  queue.acknowledge(revision: "2")
  #expect(wait() == .seconds(1))
  #expect(wait() == .seconds(2))
}

/// The person presses Save while a try waits: each press sends, and none makes the wait longer.
@Test func aSaveWhileATryWaitsDoesNotMakeTheNextWaitsLonger() {
  var queue = queue(typed: "a")
  #expect(queue.takeRetry(afterNoAnswer: false) == .seconds(1))
  for _ in 0..<3 { #expect(queue.takeRetry(afterNoAnswer: false) == nil) }
  queue.retryWaits = false
  #expect(queue.takeRetry(afterNoAnswer: false) == .seconds(2))
}

/// The pane takes no keystroke until its last edit is in the file, so it goes on trying also when
/// what is left is less than the client keeps.
@MainActor @Test func aPausedPaneGoesOnTryingAfterPartOfItsTextIsTaken() async throws {
  let engine = FakeFileEngine(lines: ["one"])
  try await engine.open()
  engine.client.disconnect()
  engine.pasteFull()
  #expect(engine.view?.takesEdits == false)
  // The first answer is read, and none after it.
  engine.beforeAnswer = (.fileWrite, { engine.unreadableAnswer = ClientFailure.invalidFrame })
  try await engine.connect()

  let queue = try #require(engine.client.editorWriteQueues["file-1"])
  #expect(engine.lines.first?.utf8.count == ProtocolLimits.editorEditBytes + "one".utf8.count)
  #expect(queue.hasUnacknowledged && !queue.isFull)
  #expect(engine.view?.takesEdits == false)
  #expect(engine.pauseText == ClientPolicy.editorEditsFullSending)
  #expect(queue.retryWaits)
}

/// Every request that changes the text of a file the client holds, other than a keystroke:
/// `.fileWrite` is the substitution of the Vim mode, and `.fileSave` puts the disk's text in the
/// place of the draft when it says so (`keep`).
let commandsThatChangeTheText: [RequestMethod] = [
  .fileWrite, .fileSave, .fileFormat, .fileRevert, .fileUndo, .fileRedo, .fileReplace,
  .fileSearch, .editorReviewAccept, .editorReviewReject, .writingFormat, .writingVariantSelect,
  .writingVariantRemove,
]

/// A command that changes the whole text in the engine makes what is still held here an edit of a
/// text that is gone: the held edits go first, and the command names the text they made.
@MainActor
@Test(arguments: commandsThatChangeTheText)
func aCommandThatChangesTheTextSendsWhatIsHeldFirst(method: RequestMethod) async throws {
  let engine = FakeFileEngine(lines: ["one"])
  let client = engine.client
  try await engine.open()
  if method.rawValue.hasPrefix("writing") { engine.showAsWriting() }
  engine.unreadableAnswer = ClientFailure.invalidFrame
  engine.type("!", line: 0, column: 3)
  await client.settleEditorWrites("file-1")
  let shown = engine.document.revision
  // Held edits that cannot be sent stop the command.
  await run(method, on: client, shown: shown)
  #expect(engine.commands.isEmpty)
  #expect(engine.lines == ["one"])

  engine.unreadableAnswer = nil
  await run(method, on: client, shown: shown)
  #expect(!client.hasUnacknowledgedEdits("file-1"))
  guard method != .fileWrite else {
    #expect(engine.lines == ["two"])
    return
  }
  let command = try #require(engine.commands.first)
  #expect(command.method == method)
  #expect(command.lines == ["one!"])
  // One made on a hunk the person saw keeps the revision they saw it on, and a replacement in
  // the project and a plain save name none.
  let named: [RequestMethod: String] = [
    .editorReviewAccept: shown, .editorReviewReject: shown, .fileSearch: "", .fileSave: "",
  ]
  #expect(command.base == named[method] ?? engine.document.revision)
}

/// A frozen engine does what it was sent once it goes on. The person saw nothing happen and was
/// told so: nothing may happen then, and nothing is asked again on the next connection.
/// A plain save changes no text (contract 09, item 14a), so it is not one of them.
@MainActor
@Test(
  arguments: commandsThatChangeTheText.filter { $0 != .fileSave } + [
    .editorReviewComment, .projectEntryCreate, .projectEntryRename, .projectEntryDelete,
  ])
func aCommandAFrozenEngineDoesNotAnswerIsNeverDoneLater(method: RequestMethod) async throws {
  let engine = FakeFileEngine(lines: ["one!"])
  try await engine.open()
  if method.rawValue.hasPrefix("writing") { engine.showAsWriting() }
  let shown = engine.document.revision
  engine.freeze()
  await run(method, on: engine.client, shown: shown)
  #expect(engine.shown == ["one!"])
  let ofTheFile = ![.fileSearch, .editorReviewComment].contains(method)
  if ofTheFile, !method.rawValue.hasPrefix("project") {
    #expect(engine.view?.commandNotice == ClientPolicy.editorCommandNotDone)
  }

  engine.thaw()
  try await engine.connect()
  #expect(engine.commands.isEmpty)
  #expect(engine.writes.isEmpty)
  #expect(engine.lines == ["one!"])
  #expect(engine.view?.commandNotice == nil)
}

/// The engine writes no file with unsaved text in it: a person whose edits were held hears that in
/// its words, as one whose edits were not, and the edits are in the file's draft.
@MainActor @Test func aReplacementInTheProjectSaysThatTheFileHasUnsavedText() async throws {
  let engine = FakeFileEngine(lines: ["one"])
  let client = engine.client
  try await engine.open()
  let replace = {
    @MainActor in
    _ = try await client.searchEditorFiles(
      workspaceId: "workspace-1", query: "one", replacement: "two")
  }
  client.disconnect()
  engine.type("!", line: 0, column: 3)
  // Without a connection nothing is asked, and the edits stay.
  await #expect { try await replace() } throws: {
    $0.localizedDescription == ClientFailure.disconnected.localizedDescription
  }
  #expect(engine.commands.isEmpty)
  #expect(engine.shown == ["one!"])
  #expect(client.hasUnacknowledgedEdits("file-1"))

  try await engine.connect()
  engine.type("?", line: 0, column: 4)
  await #expect { try await replace() } throws: {
    $0.localizedDescription == "Project replacement includes a dirty file"
  }
  #expect(engine.lines == ["one!?"])
  #expect(!client.hasUnacknowledgedEdits("file-1"))
  #expect(engine.view?.takesEdits == true)
  #expect(client.problem == nil)
}

/// A key typed over a conflict got no answer, and the person keeps their draft: the key is part of
/// it, so it goes first. While it cannot be sent nothing is kept, and the conflict stays.
@MainActor @Test func keepingTheDraftSendsFirstWhatGotNoAnswer() async throws {
  let engine = FakeFileEngine(lines: ["one"])
  let client = engine.client
  try await engine.openWithADraft()
  engine.changeOnDisk(["theirs"])
  client.upsertEditor(engine.document)
  let shown = engine.document.revision
  engine.unreadableAnswer = ClientFailure.invalidFrame
  engine.type("?", line: 0, column: 4)
  await client.settleEditorWrites("file-1")
  await #expect {
    try await engine.keepDraft(at: shown)
  } throws: {
    $0.localizedDescription == ClientPolicy.editorEditsHeld
  }
  #expect(engine.conflicted)
  #expect(engine.lines == ["one!"])

  engine.unreadableAnswer = nil
  try await engine.keepDraft(at: shown)
  #expect(engine.lines == ["one!?"])
  #expect(!engine.conflicted)
  #expect(!client.hasUnacknowledgedEdits("file-1"))
  #expect(engine.view?.refusal == nil)
}

/// The key is on its way when the command comes: the substitution reads the text with it.
@MainActor @Test func aSubstitutionWaitsForTheKeyThatIsOnItsWay() async throws {
  let engine = FakeFileEngine(lines: ["one"])
  try await engine.open()
  engine.type("!", line: 0, column: 3)
  _ = try await engine.client.substituteEditorFile(
    fileId: "file-1", pattern: "one!", replacement: "two", everyMatch: true)
  #expect(engine.lines == ["two"])
  #expect(engine.writes.map(\.base) == ["1", "2"])
}

/// Restoring a version after typing sends the waiting edit first and names the revision it made.
@MainActor @Test func aRevertAfterTypingUsesTheRevisionAfterWaitingEdits() async throws {
  let engine = FakeFileEngine(lines: ["one"])
  try await engine.open()
  let answer = try #require(engine.client.requestStub)
  var sentBase: String?
  engine.client.requestStub = { method, params in
    guard method == .fileRevert else { return try await answer(method, params) }
    let request = try params.decoded(FileRevertParams.self)
    sentBase = request.baseRevision
    guard request.baseRevision == "\(engine.revision)" else {
      throw ClientFailure.remote(ErrorKind.stale_version.rawValue, "File revision changed")
    }
    engine.lines = ["zero"]
    engine.revision += 1
    engine.dirty = false
    return try .encoded(FileRevertResult(file: engine.document))
  }

  engine.type("!", line: 0, column: 3)
  _ = try await engine.client.revertEditorFile("file-1", versionId: "v1")
  #expect(sentBase == "2")
  #expect(engine.lines == ["zero"])
  #expect(engine.shown == ["zero"])
  #expect(engine.view?.file.revision == "3")
}

/// The stand-in gives most of these an answer that cannot be read, which is after what is asked.
@MainActor private func run(
  _ method: RequestMethod, on client: EngineClient, shown: String
) async {
  let start = TextPosition(line: 0, column: 0)
  let query = FileFindQuery(text: "one!", caseSensitive: true, wholeWord: false, regex: false)
  do {
    switch method {
    case .fileWrite:
      _ = try await client.substituteEditorFile(
        fileId: "file-1", pattern: "one!", replacement: "two", everyMatch: true)
    case .fileSave: try await client.saveEditorFile("file-1")
    case .fileFormat: _ = try await client.formatEditorFile("file-1")
    case .fileRevert: _ = try await client.revertEditorFile("file-1", versionId: "v")
    case .fileUndo: _ = try await client.replayEditorHistory("file-1", direction: .undo)
    case .fileRedo: _ = try await client.replayEditorHistory("file-1", direction: .redo)
    case .fileReplace:
      _ = try await client.replaceInEditorFile(
        "file-1", query: query, replacement: "two", range: nil)
    case .fileSearch:
      _ = try await client.searchEditorFiles(
        workspaceId: "workspace-1", query: "one!", replacement: "two")
    case .editorReviewAccept:
      _ = try await client.acceptEditorReview(fileId: "file-1", hunkId: "h", baseRevision: shown)
    case .editorReviewReject:
      _ = try await client.rejectEditorReview(fileId: "file-1", hunkId: "h", baseRevision: shown)
    case .writingFormat:
      _ = try await client.formatWritingDocument(
        fileId: "file-1", range: TextRange(start: start, end: start), kind: .bold)
    case .writingVariantSelect:
      _ = try await client.selectWritingVariant(fileId: "file-1", lineId: "l", variantId: "v")
    case .writingVariantRemove:
      _ = try await client.removeWritingVariant(fileId: "file-1", lineId: "l", variantId: "v")
    case .editorReviewComment:
      _ = try await client.commentOnEditorReview(
        fileId: "file-1", range: TextRange(start: start, end: start), body: "why")
    case .projectEntryCreate:
      _ = try await client.createProjectEntry(workspaceId: "workspace-1", path: "b", kind: .file)
    case .projectEntryRename:
      try await client.renameProjectEntry(workspaceId: "workspace-1", from: "b", to: "c")
    case .projectEntryDelete:
      _ = try await client.deleteProjectEntry(workspaceId: "workspace-1", path: "b")
    default: Issue.record("no command for \(method.rawValue)")
    }
  } catch {}
}

/// The engine refused the edits and the file is the one they were typed on: only the discard says
/// that the page is another text.
@MainActor @Test func aDiscardDrawsThePageAgainWhenTheFileDidNotChange() async throws {
  let engine = FakeFileEngine(lines: ["one"])
  try await engine.open()
  let before = try #require(engine.view).pageIdentity
  engine.refusal = .remote(ErrorKind.disk_full.rawValue, "The disk is full")
  engine.type("!", line: 0, column: 3)
  await engine.client.settleEditorWrites("file-1")
  // The view has the typed text already.
  #expect(engine.shown == ["one!"])
  #expect(engine.view?.pageIdentity == before)

  try await engine.client.discardRefusedEditorEdits("file-1")

  #expect(engine.shown == ["one"])
  #expect(engine.view?.viewport?.file.revision == "1")
  #expect(engine.view?.pageIdentity != before)
}

/// Whether a click on another file, which does not open here, asks the engine for a preview.
@MainActor private func clickAsksForAPreview(
  _ engine: FakeFileEngine, in workspaceId: String = "workspace-1"
) async throws -> Bool {
  let client = engine.client
  let answer = try #require(client.requestStub)
  defer { client.requestStub = answer }
  var asked: Bool?
  client.requestStub = { method, params in
    guard method == .fileOpen else { return try await answer(method, params) }
    asked = try params.decoded(FileOpenParams.self).preview == true
    throw ClientFailure.remote(ErrorKind.not_found.rawValue, "No such file")
  }
  // The file does not open: what was asked is the test.
  _ = try? await client.openEditorFile(workspaceId: workspaceId, path: "b.txt", preview: true)
  let preview = asked
  return try #require(preview)
}

/// For a preview the engine closes the last one when it knows of no edit of it. It knows of none it
/// refused or did not answer.
@MainActor @Test(arguments: [true, false])
func aPreviewClosesNoTabWithTextTheEngineDoesNotHave(refused: Bool) async throws {
  let engine = FakeFileEngine(lines: ["one"])
  try await engine.open()
  #expect(try await clickAsksForAPreview(engine))
  if refused {
    engine.refusal = .remote(ErrorKind.disk_full.rawValue, "The disk is full")
  } else {
    engine.unanswered = .max
  }
  engine.type("!", line: 0, column: 3)
  await engine.client.settleEditorWrites("file-1")
  #expect(try await !clickAsksForAPreview(engine))
  #expect(try await clickAsksForAPreview(engine, in: "workspace-2"))

  // The engine has the text: the next click is a preview again.
  (engine.refusal, engine.unanswered) = (nil, 0)
  engine.client.retryRefusedEditorEdits("file-1")
  engine.client.sendAgainWhatWasUnanswered("file-1")
  await engine.client.settleEditorWrites("file-1")
  #expect(engine.lines == ["one!"])
  #expect(try await clickAsksForAPreview(engine))
}

/// The engine closes no tab but the preview: the text of another one stands in nobody's way.
@MainActor @Test func textInATabThatStaysLeavesTheNextClickAPreview() async throws {
  let engine = try await FakeFileEngine.refusing(.disk_full, "The disk is full")
  engine.type("!", line: 0, column: 3)
  await engine.client.settleEditorWrites("file-1")
  func list(preview: Bool, at revision: String?) {
    engine.client.editorWorkspace.tabs["workspace-1"] = [
      EditorTab(
        paneId: "pane-1", fileId: "file-1", path: "src/a.txt", preview: preview,
        previewRevision: revision)
    ]
  }
  list(preview: false, at: nil)
  #expect(try await clickAsksForAPreview(engine))
  // The file has another revision than the preview was opened at, so the engine keeps the tab.
  list(preview: true, at: "7")
  #expect(try await clickAsksForAPreview(engine))
  list(preview: true, at: "1")
  #expect(try await !clickAsksForAPreview(engine))
}

/// A paste past `editorEditBytes` (even past `capsEditorUnsentBytes`) pauses with Discard and no
/// retry before anything is sent, keeping the pasted text on screen.
@MainActor @Test func anOversizedPastePausesWithDiscardAndNeverRetries() async throws {
  let engine = FakeFileEngine(lines: ["one"])
  try await engine.open()
  let huge = String(repeating: "é", count: ClientPolicy.capsEditorUnsentBytes / 2 + 1)
  engine.type(huge, line: 0, column: 3)
  await engine.client.settleEditorWrites("file-1")

  let view = try #require(engine.view)
  let refusal = try #require(view.refusal)
  let queue = try #require(engine.client.editorWriteQueues["file-1"])
  #expect(engine.writes.isEmpty)
  #expect(engine.shown == ["one" + huge])
  #expect(!view.takesEdits && refusal.offersDiscard && !refusal.offersRetry)
  #expect(queue.halt == .refused && !queue.retryWaits)
  #expect(engine.pauseText == EditorEditRefusal.paused(ClientFailure.tooLargeToSend))
}

@MainActor @Test func deletingAnEntrySettlesUnsentEditsAtOrBelowItsPath() async throws {
  let engine = FakeFileEngine(lines: ["one"])
  try await engine.open()
  await engine.typeWithAnUnreadableAnswer()
  let client = engine.client

  for (path, permanent) in [("src", false), ("src/a.txt", true)] {
    await #expect {
      _ = try await client.deleteProjectEntry(
        workspaceId: "workspace-1", path: path, permanent: permanent)
    } throws: {
      $0.localizedDescription == "a.txt: \(ClientPolicy.editorEditsCloseAgain)"
    }
  }
  #expect(engine.commands.isEmpty)

  // A path that only shares a text prefix does not match "src/a.txt".
  _ = try? await client.deleteProjectEntry(workspaceId: "workspace-1", path: "sr")
  #expect(engine.commands.map(\.method) == [.projectEntryDelete])

  engine.unreadableAnswer = nil
  _ = try? await client.deleteProjectEntry(workspaceId: "workspace-1", path: "src")
  #expect(engine.lines == ["one!"])
  #expect(!client.hasUnacknowledgedEdits("file-1"))
  #expect(engine.commands.map(\.method) == [.projectEntryDelete, .projectEntryDelete])
}
