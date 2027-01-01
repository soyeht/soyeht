import Foundation
import SoyehtProtocol
import Testing

@testable import SoyehtClient

/// The questions a rule asked, and what it answered the application.
@MainActor private final class Quit {
  var asked: [QuestionPresentation] = []
  var replies: [Bool] = []
  var answer = QuestionPresentation.Answer.dismiss
  /// What the copy that takes over recorded when it was started.
  var started: [String] = []
  var rule: QuitRule!

  init(_ clients: [EngineClient], within bound: Duration = TestDeadline.quiet) {
    rule = QuitRule(
      clients: { clients }, bound: bound,
      ask: { [unowned self] question in
        self.asked.append(question)
        return self.answer
      })
  }

  func request() -> QuitRule.Reply {
    rule.quitRequested { [unowned self] in self.replies.append($0) }
  }

  /// Asks to quit and waits for the answer, which is to stay.
  func requestAndStay(sourceLocation: SourceLocation = #_sourceLocation) async throws {
    #expect(request() == .later, sourceLocation: sourceLocation)
    try await waitUntil({ replies == [false] }, sourceLocation: sourceLocation)
  }
}

/// The path of a file of the vector, which is its name when it gives none.
private func path(of file: JsonValue) throws -> String {
  let name = try need(file["file"].string, "file")
  let path: String = try file["path"] == .null ? name : need(file["path"].string, "path")
  #expect(WorkspaceFolderPolicy.name(of: path) == name, "\(path) is not a path of \(name)")
  return path
}

/// The files of a case of `contracts/vectors/quit-unsent-edits.json`, each with an engine and a
/// client of its own.
@MainActor private final class HeldFiles {
  private var engines: [String: FakeFileEngine] = [:]

  /// Makes the file hold a change, and its engine do what `send` says when the quit sends it.
  func hold(_ file: JsonValue) async throws {
    try ContractVector.expectKeys(file, ["file", "path", "send", "words"], "a held file")
    let at = try path(of: file)
    let engine: FakeFileEngine
    if let known = engines[at] {
      engine = known
    } else {
      engine = FakeFileEngine(lines: ["one"], path: at)
      engines[at] = engine
      try await engine.open()
      if file["send"].string == "refusedBefore" {
        engine.refusal = try refusal(of: file)
      } else {
        // An answer that cannot be read leaves the edit here with no try of its own.
        engine.unreadableAnswer = ClientFailure.invalidFrame
      }
      engine.type("!", line: 0, column: 3)
      await engine.client.settleEditorWrites("file-1")
    }
    engine.client.problem = nil
    engine.refusal = nil
    switch try need(file["send"].string, "send") {
    case "sent": engine.unreadableAnswer = nil
    case "notSent": engine.unreadableAnswer = ClientFailure.invalidFrame
    case "refused":
      engine.unreadableAnswer = nil
      engine.refusal = try refusal(of: file)
    // Refused already: the engine would take it now, so a send of it would show.
    case "refusedBefore": engine.unreadableAnswer = nil
    default: Issue.record("the vector has a send this test does not know: \(file["send"])")
    }
  }

  private func refusal(of file: JsonValue) throws -> ClientFailure {
    .remote(ErrorKind.disk_full.rawValue, try need(file["words"].string, "words"))
  }

  var clients: [EngineClient] { engines.values.map(\.client) }

  var held: [String] {
    engines.filter { !$0.value.client.filesWithUnsentEdits.isEmpty }.keys.sorted()
  }

  func lines(of path: String) -> [String] { engines[path]?.lines ?? [] }
}

@MainActor @Test func aQuitIsDecidedAsTheOtherClientsDecideIt() async throws {
  let vector = try ContractVector.load("quit-unsent-edits")
  for scenario in ContractVector.cases(vector, "quits") {
    let name = try need(scenario["name"].string, "name")
    let files = HeldFiles()
    let quit = Quit([])
    quit.rule.clients = { files.clients }
    for request in ContractVector.cases(scenario, "requests") {
      try ContractVector.expectKeys(
        request, ["held", "requestedAgain", "asked", "answer", "quits", "stillHeld"], name)
      let held = try need(request["held"].array, "held")
      for file in held { try await files.hold(file) }
      let paths = try held.map { try path(of: $0) }
      #expect(files.held == paths.sorted(), "\(name)")
      let message: String? =
        try request["asked"] == .null ? nil : need(request["asked"].string, "asked")
      if message != nil {
        switch try need(request["answer"].string, "answer") {
        case "keep": quit.answer = .dismiss
        case "quit": quit.answer = .confirm
        default: Issue.record("\(name): an answer this test does not know")
        }
      }
      let (questions, replies) = (quit.asked.count, quit.replies.count)

      var quits = true
      if quit.request() == .later {
        // A request that comes while this one is decided is answered with it.
        if request["requestedAgain"].bool == true { #expect(quit.request() == .later) }
        try await waitUntil { quit.replies.count > replies }
        quits = quit.replies.last == true
        #expect(quit.replies.count == replies + 1, "\(name)")
      }

      #expect(quits == request["quits"].bool, "\(name)")
      let said = quit.asked.dropFirst(questions).map(\.message)
      #expect(said == [message].compactMap { $0 }, "\(name)")
      let stillHeld = try ContractVector.strings(request["stillHeld"], "stillHeld")
      #expect(files.held == stillHeld, "\(name)")
      for file in paths where !stillHeld.contains(file) {
        #expect(files.lines(of: file) == ["one!"], "\(name): \(file) is in its engine")
      }
    }
  }
}

@MainActor @Test func theFilesAreNamedAsTheOtherClientsNameThem() throws {
  let vector = try ContractVector.load("quit-unsent-edits")
  #expect(vector["quitFilesNamed"] == .integer(Int64(ClientPolicy.capsQuitFilesNamed)))
  for example in ContractVector.cases(vector, "sentences") {
    let files = try need(example["files"].array, "files")
    for file in files { try ContractVector.expectKeys(file, ["file", "path"], "a file") }
    let paths = try files.map { try path(of: $0) }
    let names = EngineClient.unsentEditNames(paths)
    let said = names.isEmpty ? nil : EngineClient.unsentEditsSentence(names)
    #expect(said == example["sentence"].string, "\(example["name"].string ?? "")")
  }
  // With no file there is nothing to say.
  #expect(EngineClient(socket: "").unsentEditsNote(ClientPolicy.quitUnsentLoss) == nil)
}

@MainActor @Test func aQuitWithoutAConnectionIsHeld() async throws {
  let engine = try await FakeFileEngine.typedOffline()
  let quit = Quit([engine.client])

  try await quit.requestAndStay()

  #expect(quit.asked == [.quitLosingEdits(in: ["a.txt"])])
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
  await engine.typeWithAnUnreadableAnswer()
  (engine.unreadableAnswer, engine.client.problem) = (nil, nil)
  engine.refusal = .remote(ErrorKind.disk_full.rawValue, "The disk is full.")
  let quit = Quit([engine.client])

  try await quit.requestAndStay()

  #expect(
    quit.asked == [.quitLosingEdits(in: ["a.txt"], refusals: ["The disk is full."])])
  #expect(quit.asked.first?.message.contains("The disk is full.") == true)
  #expect(engine.client.hasUnacknowledgedEdits("file-1"))
  #expect(engine.client.problem == nil)
}

/// A key that waits here while another writer makes `text` of the file it was typed on.
@MainActor private func keyWaitingOverAChange(
  to text: [String], in mode: PaneMode
) async throws -> FakeFileEngine {
  let engine = FakeFileEngine(lines: ["one", "two"])
  try await engine.open()
  var pane = engine.pane
  pane.mode = mode
  engine.client.panes = [pane]
  await engine.typeWithAnUnreadableAnswer()
  (engine.unreadableAnswer, engine.client.problem) = (nil, nil)
  engine.changeOnDisk(text)
  return engine
}

/// The send a quit makes puts a key on the text of another writer as any send does (item 14a): one
/// whose line only moved is in the file, so nothing is asked.
@MainActor @Test(arguments: [PaneMode.editor, .writing])
func aQuitSendsAKeyToItsLineThatAnotherWriterMoved(mode: PaneMode) async throws {
  let engine = try await keyWaitingOverAChange(to: ["zero", "one", "two"], in: mode)
  let quit = Quit([engine.client])

  #expect(quit.request() == .later)
  try await waitUntil { quit.replies == [true] }

  #expect(quit.asked.isEmpty)
  #expect(engine.lines == ["zero", "one!", "two"])
}

/// One whose line changed has no sure place: the question says why, and with the app kept open the
/// text stays on screen, in a writing pane too.
@MainActor @Test(arguments: [PaneMode.editor, .writing])
func aQuitAsksAboutAKeyWhoseLineAnotherWriterChanged(mode: PaneMode) async throws {
  let engine = try await keyWaitingOverAChange(to: ["not one", "two"], in: mode)
  let quit = Quit([engine.client])

  try await quit.requestAndStay()

  #expect(
    quit.asked == [.quitLosingEdits(in: ["a.txt"], refusals: [ClientPolicy.editorEditsStale])])
  #expect(engine.lines == ["not one", "two"])
  #expect(engine.shown == ["one!", "two"])
  #expect(engine.client.hasUnacknowledgedEdits("file-1"))
  #expect(engine.client.problem == nil)
}

@MainActor @Test func theCopyThatTakesOverStartsOnlyWhenTheQuitIsCertain() async throws {
  let engine = try await FakeFileEngine.typedOffline()
  let quit = Quit([engine.client])
  quit.rule.startAtQuit {
    quit.started.append("start after \(quit.asked.count) questions")
    return true
  }

  #expect(quit.request() == .later)
  try await waitUntil { quit.replies == [false] }
  // The app stays open, the only copy running.
  #expect(quit.started.isEmpty)

  quit.answer = .confirm
  #expect(quit.request() == .later)
  try await waitUntil { quit.replies == [false, true] }
  #expect(quit.started == ["start after 2 questions"])

  // Started once: with nothing held the next request is answered at once.
  let next = Quit([])
  next.rule.startAtQuit { false }
  #expect(next.request() == .later)
  try await waitUntil { next.replies == [false] }
  #expect(next.request() == .now)
}

@MainActor @Test func theQuitQuestionKeepsTheAppByDefault() {
  let question = QuestionPresentation.quitLosingEdits(in: ["a.txt"])

  #expect(question.primary == .dismiss)
  #expect(question.keys(of: .dismiss) == [.returnKey, .escape])
  #expect(question.keys(of: .confirm) == [.commandDelete])
  #expect(question.label(of: .dismiss) == ClientPolicy.quitUnsentKeep)
}

@MainActor @Test func aQuitWhileMayEndAsksIsCancelledSoTheCallerStaysInControl() async throws {
  let engine = try await FakeFileEngine.typedOffline()
  var resume: CheckedContinuation<QuestionPresentation.Answer, Never>?
  var replies: [Bool] = []
  let rule = QuitRule(
    clients: { [engine.client] }, bound: .milliseconds(20),
    ask: { _ in await withCheckedContinuation { resume = $0 } })

  let ending = Task { await rule.mayEnd() }
  try await waitUntil { resume != nil }
  #expect(rule.quitRequested { replies.append($0) } == .later)
  resume?.resume(returning: .confirm)

  #expect(await ending.value)
  #expect(replies == [false])
  #expect(rule.quitRequested { replies.append($0) } == .now)
}

@MainActor @Test func whatIsAboutToLetAClientGoIsToldTheFilesItLoses() async throws {
  let loss = ClientPolicy.machineRemoveUnsentLoss
  #expect(EngineClient(socket: "").unsentEditsNote(loss) == nil)

  let engine = try await FakeFileEngine.typedOffline()

  #expect(
    engine.client.unsentEditsNote(loss)
      == "\(EngineClient.unsentEditsSentence(["a.txt"])) \(loss)")
}
