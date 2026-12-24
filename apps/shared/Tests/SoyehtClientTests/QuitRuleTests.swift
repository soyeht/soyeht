import Foundation
import SoyehtProtocol
import Testing

@testable import SoyehtClient

/// The questions a rule asked, and what it answered the application.
@MainActor private final class Quit {
  var asked: [QuestionPresentation] = []
  var replies: [Bool] = []
  var answer = QuestionPresentation.Answer.dismiss
  private(set) var rule: QuitRule!

  init(_ clients: [EngineClient], within bound: Duration = TestDeadline.quiet) {
    rule = QuitRule(
      clients: { clients }, bound: bound,
      ask: { [unowned self] question in
        asked.append(question)
        return answer
      })
  }

  func request() -> QuitRule.Reply { rule.quitRequested { [unowned self] in replies.append($0) } }
}

@MainActor private func heldEdits() async throws -> FakeFileEngine {
  let engine = FakeFileEngine(lines: ["one"])
  try await engine.open()
  engine.client.disconnect()
  engine.type("!", line: 0, column: 3)
  return engine
}

@MainActor @Test func aQuitWithTextNoEngineHasIsHeldAndAsked() async throws {
  let engine = try await heldEdits()
  let quit = Quit([engine.client])

  #expect(quit.request() == .later)
  try await waitUntil { quit.replies == [false] }

  #expect(quit.asked == [.quitLosingEdits(in: ["a.txt"])])
  #expect(engine.client.hasUnacknowledgedEdits("file-1"))

  quit.answer = .confirm
  #expect(quit.request() == .later)
  try await waitUntil { quit.replies == [false, true] }
  #expect(quit.asked.count == 2)
}

@MainActor @Test func textThatReachesTheEngineAtTheQuitIsNotAskedAbout() async throws {
  let engine = FakeFileEngine(lines: ["one"])
  try await engine.open()
  engine.unanswered = 1
  engine.type("!", line: 0, column: 3)
  await engine.client.settleEditorWrites("file-1")
  #expect(engine.client.hasUnacknowledgedEdits("file-1"))
  let quit = Quit([engine.client])

  #expect(quit.request() == .later)
  try await waitUntil { quit.replies == [true] }

  #expect(quit.asked.isEmpty)
  #expect(engine.lines == ["one!"])
}

@MainActor @Test func aQuitWithNothingHeldGoesAtOnce() async throws {
  let engine = FakeFileEngine(lines: ["one"])
  try await engine.openWithADraft()
  let quit = Quit([engine.client, EngineClient(socket: "")])

  #expect(quit.request() == .now)
  #expect(!quit.rule.holdsEdits)
  #expect(quit.asked.isEmpty && quit.replies.isEmpty)
}

@MainActor @Test func anEngineThatDoesNotAnswerHoldsTheQuitOnlyForTheBound() async throws {
  let engine = FakeFileEngine(lines: ["one"])
  try await engine.open()
  engine.client.requestStub = { _, _ in
    // Nothing comes back for as long as the test runs.
    try await Task.sleep(for: .seconds(3600))
    return .object([:])
  }
  engine.type("!", line: 0, column: 3)
  let quit = Quit([engine.client], within: .milliseconds(20))

  #expect(quit.request() == .later)
  // A second request while the first is decided asks nothing more.
  #expect(quit.request() == .later)
  try await waitUntil { quit.replies == [false] }

  #expect(quit.asked.count == 1)
  engine.client.editorWriteTasks["file-1"]?.cancel()
}

@MainActor @Test func anEditRefusedAtTheQuitIsNeitherSentNorDroppedAndSaysWhy() async throws {
  let engine = FakeFileEngine(lines: ["one"])
  try await engine.open()
  // A writing document, whose pane otherwise drops a refused edit and tells of it in an alert.
  var writing = engine.pane
  writing.mode = .writing
  engine.client.panes = [writing]
  // An answer that cannot be read leaves the edit here with no try of its own.
  engine.unreadableAnswer = ClientFailure.invalidFrame
  engine.type("!", line: 0, column: 3)
  await engine.client.settleEditorWrites("file-1")
  (engine.unreadableAnswer, engine.client.problem) = (nil, nil)
  engine.refusal = .remote(ErrorKind.disk_full.rawValue, "The disk is full.")
  let quit = Quit([engine.client])

  #expect(quit.request() == .later)
  try await waitUntil { quit.replies == [false] }

  #expect(
    quit.asked == [.quitLosingEdits(in: ["a.txt"], refusals: ["The disk is full."])])
  #expect(quit.asked.first?.message.contains("The disk is full.") == true)
  #expect(engine.client.hasUnacknowledgedEdits("file-1"))
  #expect(engine.client.problem == nil)
}

@MainActor @Test func theCopyThatTakesOverStartsOnlyWhenTheQuitIsCertain() async throws {
  let engine = try await heldEdits()
  let quit = Quit([engine.client])
  var order: [String] = []
  quit.rule.startAtQuit {
    order.append("start after \(quit.asked.count) questions")
    return true
  }

  #expect(quit.request() == .later)
  try await waitUntil { quit.replies == [false] }
  // The app stays open, the only copy running.
  #expect(order.isEmpty)

  quit.answer = .confirm
  #expect(quit.request() == .later)
  try await waitUntil { quit.replies == [false, true] }
  #expect(order == ["start after 2 questions"])

  // Started once: with nothing held the next request is answered at once.
  let next = Quit([])
  next.rule.startAtQuit { false }
  #expect(next.request() == .later)
  try await waitUntil { next.replies == [false] }
  #expect(next.request() == .now)
}

@MainActor @Test func theQuitQuestionKeepsTheAppByDefaultAndNamesAFewFiles() {
  let question = QuestionPresentation.quitLosingEdits(in: ["a", "b", "c", "d", "e"])

  #expect(question.primary == .dismiss)
  #expect(question.keys(of: .dismiss) == [.returnKey, .escape])
  #expect(question.keys(of: .confirm) == [.commandDelete])
  #expect(question.label(of: .dismiss) == ClientPolicy.quitUnsentKeep)
  #expect(question.message.hasPrefix("The last changes to a, b, c and 2 more are not"))
  #expect(
    EngineClient.unsentEditsSentence(["a"])
      == "The last changes to a are not in the file yet.")
}

@MainActor @Test func whatIsAboutToLetAClientGoIsToldTheFilesItLoses() async throws {
  let loss = ClientPolicy.machineRemoveUnsentLoss
  #expect(EngineClient(socket: "").unsentEditsNote(loss) == nil)

  let engine = try await heldEdits()

  #expect(
    engine.client.unsentEditsNote(loss)
      == "\(EngineClient.unsentEditsSentence(["a.txt"])) \(loss)")
}
