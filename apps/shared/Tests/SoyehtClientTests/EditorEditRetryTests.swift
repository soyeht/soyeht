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
@MainActor @Test func aSaveWhileATryWaitsDoesNotMakeTheNextWaitsLonger() async throws {
  let engine = FakeFileEngine(lines: ["one"])
  try await engine.open()
  engine.unreadableAnswer = ClientFailure.invalidFrame
  engine.type(engine.fullPaste, line: 0, column: 0)
  await engine.client.settleEditorWrites("file-1")
  for _ in 0..<3 {
    // As if the first try still waited, however slow this machine is.
    engine.client.editorWriteQueues["file-1"]?.retryWaits = true
    await #expect(throws: ClientFailure.self) {
      try await engine.client.saveEditorFile("file-1")
    }
  }
  var queue = try #require(engine.client.editorWriteQueues["file-1"])
  queue.retryWaits = false
  #expect(queue.takeRetry(afterNoAnswer: false) == .seconds(2))
}

/// The pane takes no keystroke until its last edit is in the file, so it goes on trying also when
/// what is left is less than the client keeps.
@MainActor @Test func aPausedPaneGoesOnTryingAfterPartOfItsTextIsTaken() async throws {
  let engine = FakeFileEngine(lines: ["one"])
  try await engine.open()
  engine.client.disconnect()
  let half = String(engine.fullPaste.prefix(ClientPolicy.capsEditorUnsentBytes / 2))
  engine.type(half, line: 0, column: 0)
  engine.type(half, line: 0, column: 0)
  #expect(engine.view?.takesEdits == false)
  // The first answer is read, and none after it.
  engine.beforeAnswer = (.fileWrite, { engine.unreadableAnswer = ClientFailure.invalidFrame })
  try await engine.connect()

  let queue = try #require(engine.client.editorWriteQueues["file-1"])
  #expect(engine.lines == [half + "one"])
  #expect(queue.hasUnacknowledged && !queue.isFull)
  #expect(engine.view?.takesEdits == false)
  #expect(engine.pauseText == ClientPolicy.editorEditsFullSending)
  #expect(queue.retryWaits)
}

/// A command that changes the whole text in the engine makes what is still held here an edit of a
/// text that is gone: the held edits go first, and the command names the text they made.
@MainActor
@Test(
  arguments: [
    .fileFormat, .fileRevert, .editorReviewReject, .writingFormat, .writingVariantSelect,
  ] as [RequestMethod])
func aCommandThatChangesTheTextSendsWhatIsHeldFirst(method: RequestMethod) async throws {
  let engine = FakeFileEngine(lines: ["one"])
  let client = engine.client
  try await engine.open()
  engine.unreadableAnswer = ClientFailure.invalidFrame
  engine.type("!", line: 0, column: 3)
  await client.settleEditorWrites("file-1")
  let shown = engine.document.revision
  // The stand-in gives none of these an answer to read, which is after what is asked here.
  func run() async {
    do {
      let start = TextPosition(line: 0, column: 0)
      switch method {
      case .fileFormat: _ = try await client.formatEditorFile("file-1")
      case .fileRevert:
        _ = try await client.revertEditorFile("file-1", versionId: "v", baseRevision: shown)
      case .editorReviewReject:
        _ = try await client.rejectEditorReview(
          fileId: "file-1", hunkId: "h", baseRevision: shown)
      case .writingFormat:
        _ = try await client.formatWritingDocument(
          fileId: "file-1", range: TextRange(start: start, end: start), kind: .bold)
      default:
        _ = try await client.selectWritingVariant(
          fileId: "file-1", lineId: "l", variantId: "v")
      }
    } catch {}
  }
  // Held edits that cannot be sent stop the command.
  await run()
  #expect(engine.commands.isEmpty)

  engine.unreadableAnswer = nil
  await run()
  let command = try #require(engine.commands.first)
  #expect(command.method == method)
  #expect(command.lines == ["one!"])
  #expect(!client.hasUnacknowledgedEdits("file-1"))
  // One made on a version or a hunk the person saw keeps the revision they saw it on.
  let namesWhatWasSeen = method == .fileRevert || method == .editorReviewReject
  #expect(command.base == (namesWhatWasSeen ? shown : engine.document.revision))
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
