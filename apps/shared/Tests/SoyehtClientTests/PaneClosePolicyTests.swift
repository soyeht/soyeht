import SoyehtProtocol
import Testing

@testable import SoyehtClient

private func pane(
  _ id: String, mode: PaneMode, workspace: String = "w", name: String? = nil
) -> Pane {
  var value = PaneLayoutFixture.pane(id, workspace: workspace, mode: mode)
  if let name { value.name = name }
  return value
}

private func file(path: String, dirty: Bool = false, conflicted: Bool = false) -> FileDocument {
  FileDocument(
    fileId: "f", paneId: "p", workspaceId: "w", path: path, language: .plain_text, revision: "1",
    diskRevision: "1", lineCount: 1, byteCount: "1", dirty: dirty, conflicted: conflicted,
    watching: true)
}

private func workspace(_ name: String) -> Workspace {
  Workspace(workspaceId: "w", name: name, path: "/repo", layout: .object([:]))
}

@Test func aPaneThatRunsAProcessAlwaysAsksFirst() {
  for mode in [PaneMode.terminal, .agent, .web] {
    #expect(
      PaneClosePolicy.confirmation(for: pane("p", mode: mode, name: "zsh"), file: nil)
        == .runningPane(named: "zsh"))
  }
  #expect(CloseConfirmation.runningPane(named: "zsh").title == "Close zsh?")
  #expect(CloseConfirmation.runningPane(named: "  ").title == "Close pane?")
  #expect(
    CloseConfirmation.runningPane(named: "").message
      == "The process in this pane will be terminated.")
}

/// The cases of `contracts/vectors/pane-close.json`, which the desktop client passes as well.
@Test func aPaneAsksAsTheVectorSays() throws {
  let vector = try ContractVector.load("pane-close")
  for item in ContractVector.cases(vector, "panes") {
    let name = item["name"].string ?? ""
    let modeName = try #require(item["mode"].string)
    let mode = try #require(PaneMode(rawValue: modeName), "\(name)")
    let paneName = item["paneName"].string ?? ""
    let asked = PaneClosePolicy.confirmation(
      for: pane("p", mode: mode, name: paneName), file: nil)
    let confirm = item["confirm"]
    if case .null = confirm {
      #expect(asked == nil, "\(name)")
    } else {
      let title = try #require(confirm["title"].string)
      let message = try #require(confirm["message"].string)
      let confirmTitle = try #require(confirm["confirmTitle"].string)
      #expect(
        asked == CloseConfirmation(title: title, message: message, confirmTitle: confirmTitle),
        "\(name)")
    }
  }
}

@Test func aDocumentAsksOnlyWhileItHoldsUnsavedChanges() {
  let writing = pane("p", mode: .writing)
  #expect(
    PaneClosePolicy.confirmation(for: writing, file: file(path: "/repo/texts/essay.md")) == nil)
  let asked = PaneClosePolicy.confirmation(
    for: writing, file: file(path: "/repo/texts/essay.md", dirty: true))
  #expect(asked?.title == "Close essay.md?")
  #expect(asked?.message == "Unsaved changes will be lost.")
}

@Test func anEditorTabAsksOnlyWhenItsDraftConflictsWithTheDisk() {
  let editor = pane("p", mode: .editor)
  #expect(
    PaneClosePolicy.confirmation(for: editor, file: file(path: "/repo/a.rs", dirty: true)) == nil)
  #expect(PaneClosePolicy.confirmation(for: editor, file: nil) == nil)
  let asked = PaneClosePolicy.confirmation(
    for: editor, file: file(path: "/repo/a.rs", conflicted: true))
  #expect(asked?.title == "Close a.rs?")
}

@Test func aWorkspaceAsksOnlyWhenItHoldsPanes() {
  #expect(PaneClosePolicy.confirmation(for: workspace("repo"), paneCount: 0) == nil)
  let one = PaneClosePolicy.confirmation(for: workspace("repo"), paneCount: 1)
  #expect(one?.title == "Close repo?")
  #expect(one?.message.contains("its pane") == true)
  #expect(one?.confirmTitle == "Close workspace")
  let three = PaneClosePolicy.confirmation(for: workspace("repo"), paneCount: 3)
  #expect(three?.message.contains("its 3 panes") == true)
}

/// The `workspaces` cases of `contracts/vectors/pane-close.json`.
@Test func aWorkspaceAsksAsTheVectorSays() throws {
  let vector = try ContractVector.load("pane-close")
  let place = try #require(vector["places"]["mac"].string)
  for item in ContractVector.cases(vector, "workspaces") {
    let name = item["name"].string ?? ""
    let workspaceName = try #require(item["workspaceName"].string)
    let paneCount = try #require(item["paneCount"].int)
    let asked = PaneClosePolicy.confirmation(for: workspace(workspaceName), paneCount: paneCount)
    let confirm = item["confirm"]
    if case .null = confirm {
      #expect(asked == nil, "\(name)")
    } else {
      #expect(
        asked
          == CloseConfirmation(
            title: try #require(confirm["title"].string),
            message: try #require(confirm["message"].string)
              .replacingOccurrences(of: "{place}", with: place),
            confirmTitle: try #require(confirm["confirmTitle"].string)),
        "\(name)")
    }
  }
}

@MainActor @Test func theClientAsksAboutAPaneItHoldsAndAboutItsWorkspace() throws {
  let client = EngineClient(socket: "/tmp/pane-close-policy.sock")
  client.upsertWorkspace(workspace("repo"))
  let terminal = pane("t", mode: .terminal)
  try client.applyPaneCreated(
    PaneCreatedEvent(eventId: "1", at: "2026-10-19T12:00:00Z", pane: terminal))
  try client.applyPaneCreated(
    PaneCreatedEvent(eventId: "2", at: "2026-10-19T12:00:01Z", pane: pane("a", mode: .agent)))

  #expect(client.closeConfirmation(forPane: "t") == .runningPane(named: terminal.name))
  #expect(client.closeConfirmation(forPane: "missing") == nil)
  #expect(client.closeConfirmation(forWorkspace: "w")?.message.contains("its 2 panes") == true)
  #expect(client.closeConfirmation(forWorkspace: "missing") == nil)
}

@MainActor @Test func aWorkspaceTheEngineRefusesToCloseStaysAndTheClientSaysSo() async {
  let client = EngineClient(socket: "/tmp/pane-close-workspace.sock")
  client.upsertWorkspace(workspace("repo"))
  var methods: [RequestMethod] = []
  client.requestStub = { method, _ in
    methods.append(method)
    throw ClientFailure.remote("internal_error", "Engine failed")
  }

  let closed = await client.closeWorkspaceReportingFailure("w")

  #expect(!closed)
  #expect(methods == [.workspaceClose])
  #expect(client.workspaces.map(\.workspaceId) == ["w"])
  #expect(client.problem == "Couldn't close the workspace. It is still available.")
}

@MainActor @Test func aWorkspaceTheEngineClosesReportsNoProblem() async {
  let client = EngineClient(socket: "/tmp/pane-close-workspace-ok.sock")
  client.requestStub = { _, _ in .object([:]) }

  let closed = await client.closeWorkspaceReportingFailure("w")

  #expect(closed)
  #expect(client.problem == nil)
}

/// The other client's close can be told before the engine refuses this one, or after it.
@MainActor @Test(arguments: [true, false])
func closingAWorkspaceAlreadyGoneSaysNothing(toldFirst: Bool) async {
  let client = EngineClient(socket: "/tmp/pane-close-workspace-gone-\(toldFirst).sock")
  client.upsertWorkspace(workspace("repo"))
  let told = JsonValue.object(["workspaceId": .string("w")])
  client.requestStub = { _, _ in
    if toldFirst { client.applyWorkspaceClosed(told) }
    throw ClientFailure.remote(ErrorKind.not_found.rawValue, "Workspace not found")
  }

  let closed = await client.closeWorkspaceReportingFailure("w")
  if !toldFirst { client.applyWorkspaceClosed(told) }

  #expect(closed)
  #expect(client.problem == nil)
  #expect(client.workspaces.isEmpty)
}

private func textEdit() -> TextEdit {
  TextEdit(
    range: TextRange(
      start: TextPosition(line: 0, column: 0), end: TextPosition(line: 0, column: 0)),
    text: "x")
}

@MainActor private func connect(_ client: EngineClient) {
  client.connectionActor = Actor(role: .human_local, client: "test")
  client.connected = true
}

/// The requests the engine saw when the workspace `w` closed, with an edit typed in a file of
/// `editedWorkspace`.
@MainActor private func requestsWhenTheWorkspaceCloses(
  editedFileIn editedWorkspace: String, connected: Bool = true
) async throws -> (methods: [RequestMethod], closed: Bool, client: EngineClient) {
  let client = EngineClient(socket: "/tmp/pane-close-flush-\(editedWorkspace).sock")
  client.upsertWorkspace(workspace("repo"))
  var edited = file(path: "/repo/texts/essay.md", dirty: true)
  edited.workspaceId = editedWorkspace
  client.editorFiles[edited.fileId] = EditorFileView(file: edited)
  if connected { connect(client) }
  let written = try JsonValue.encoded(FileWriteResult(file: edited, changedLines: [0]))
  var methods: [RequestMethod] = []
  client.requestStub = { method, _ in
    methods.append(method)
    return method == .fileWrite ? written : .object([:])
  }
  client.enqueueEditorEdits(fileId: edited.fileId, edits: [textEdit()])
  let closed = await client.closeWorkspaceReportingFailure("w")
  return (methods, closed, client)
}

@MainActor @Test func closingAWorkspaceSendsWhatWasTypedInItsDocumentsFirst() async throws {
  let sent = try await requestsWhenTheWorkspaceCloses(editedFileIn: "w")
  #expect(sent.methods == [.fileWrite, .workspaceClose])
  #expect(sent.closed)
}

/// No file of the workspace gets an answer the client can use: the first close sends them all, and
/// the next asks for them all.
@MainActor @Test func theSecondCloseOfAWorkspaceNamesEveryFileWithoutAnAnswer() async throws {
  let client = EngineClient(socket: "/tmp/pane-close-unanswered.sock")
  client.upsertWorkspace(workspace("repo"))
  connect(client)
  var methods: [RequestMethod] = []
  client.requestStub = { method, _ in
    methods.append(method)
    if method == .fileWrite { throw ClientFailure.invalidFrame }
    return .object([:])
  }
  for (fileId, paneId) in [("f", "p"), ("g", "q")] {
    var document = file(path: "/repo/\(fileId).txt")
    (document.fileId, document.paneId) = (fileId, paneId)
    client.upsertPane(pane(paneId, mode: .editor))
    client.editorFiles[fileId] = EditorFileView(file: document)
    client.enqueueEditorEdits(fileId: fileId, edits: [textEdit()])
    await client.settleEditorWrites(fileId)
  }
  #expect(client.closeConfirmation(forWorkspace: "w")?.losingEditsIn == [])

  #expect(await !client.closeWorkspaceReportingFailure("w"))
  #expect(client.problem?.hasSuffix(ClientPolicy.editorEditsCloseAgain) == true)
  #expect(!methods.contains(.workspaceClose))

  let question = try #require(client.closeConfirmation(forWorkspace: "w"))
  #expect(question.losingEditsIn == ["f", "g"])
  #expect(question.message.hasPrefix("f.txt, g.txt: \(ClientPolicy.editorEditsLostOnClose)"))
  #expect(await client.closeWorkspaceReportingFailure("w", answered: question))
  #expect(methods.last == .workspaceClose)
}

/// Without a connection the edit is only here: the workspace stays with it.
@MainActor @Test func aWorkspaceWhoseEditsAreOnlyHereStays() async throws {
  let kept = try await requestsWhenTheWorkspaceCloses(editedFileIn: "w", connected: false)
  #expect(kept.methods.isEmpty)
  #expect(!kept.closed)
  #expect(kept.client.problem != nil)
  #expect(kept.client.hasUnacknowledgedEdits("f"))
}

@MainActor @Test func closingAWorkspaceLeavesTheDocumentsOfOthersAlone() async throws {
  let other = try await requestsWhenTheWorkspaceCloses(editedFileIn: "other", connected: false)
  #expect(other.methods == [.workspaceClose])
  #expect(other.closed)
}

private struct PlayedClose {
  /// The requests the engine saw.
  let methods: [RequestMethod]
  let client: EngineClient
  /// Without those of the tab that takes the place of the one that closed.
  var editsAndCloses: [RequestMethod] { methods.filter { $0 == .fileWrite || $0 == .paneClose } }
}

/// Plays the close of the pane `p` of a client whose file `f` holds a typed edit.
@MainActor private func closing(
  _ mode: PaneMode, typing: Bool = true, extraEditorPane: Bool = false, connected: Bool = true
) async throws -> PlayedClose {
  let client = EngineClient(socket: "/tmp/pane-close-saving-\(mode.rawValue).sock")
  client.upsertWorkspace(workspace("repo"))
  try client.applyPaneCreated(
    PaneCreatedEvent(eventId: "1", at: "2026-10-19T12:00:00Z", pane: pane("p", mode: mode)))
  if extraEditorPane {
    try client.applyPaneCreated(
      PaneCreatedEvent(eventId: "2", at: "2026-10-19T12:00:01Z", pane: pane("q", mode: mode)))
    var other = file(path: "/repo/b.swift")
    other.fileId = "g"
    other.paneId = "q"
    client.editorFiles["g"] = EditorFileView(file: other)
  }
  client.editorFiles["f"] = EditorFileView(file: file(path: "/repo/texts/essay.md"))
  if connected { connect(client) }
  let written = FileWriteResult(
    file: file(path: "/repo/texts/essay.md", dirty: true), changedLines: [0])
  var methods: [RequestMethod] = []
  client.requestStub = { method, _ in
    methods.append(method)
    return method == .fileWrite ? try JsonValue.encoded(written) : .object([:])
  }
  if typing { client.enqueueEditorEdits(fileId: "f", edits: [textEdit()]) }
  await client.closePaneSavingEdits("p")
  for _ in 0..<100 where !methods.contains(.paneClose) { await Task.yield() }
  return PlayedClose(methods: methods, client: client)
}

/// Without a connection the edit is only here: the pane stays with it, and the person is told.
@MainActor @Test func aPaneWhoseEditsAreOnlyHereStays() async throws {
  for mode in [PaneMode.writing, .editor] {
    let typed = try await closing(mode, connected: false)
    #expect(typed.methods.isEmpty, "\(mode)")
    #expect(typed.client.problem != nil, "\(mode)")
    #expect(typed.client.hasUnacknowledgedEdits("f"), "\(mode)")

    let untouched = try await closing(mode, typing: false, connected: false)
    #expect(untouched.methods == [.paneClose], "\(mode)")
  }
}

/// The engine takes the edit: it is the request before the close, and nothing is left to tell.
@MainActor @Test func closingAPaneWritesTheEditTheEngineAcceptsBeforeTheClose() async throws {
  for mode in [PaneMode.writing, .editor] {
    let closed = try await closing(mode)
    #expect(closed.editsAndCloses == [.fileWrite, .paneClose], "\(mode)")
    #expect(closed.client.problem == nil, "\(mode)")
  }
}

/// A write the engine refuses is not retried and does not keep a writing pane: the replica drops the
/// edits and reads the engine's text again, so the pane holds nothing a second close could save.
/// The person is told by `problem`.
@MainActor @Test func aRefusedEditIsReportedAndTheCloseStillGoes() async throws {
  let client = EngineClient(socket: "/tmp/pane-close-refused.sock")
  client.upsertWorkspace(workspace("repo"))
  try client.applyPaneCreated(
    PaneCreatedEvent(eventId: "1", at: "2026-10-19T12:00:00Z", pane: pane("p", mode: .writing)))
  client.editorFiles["f"] = EditorFileView(file: file(path: "/repo/texts/essay.md"))
  connect(client)
  var methods: [RequestMethod] = []
  client.requestStub = { method, _ in
    methods.append(method)
    if method == .fileWrite { throw ClientFailure.remote("internal_error", "Engine failed") }
    return .object([:])
  }
  client.enqueueEditorEdits(fileId: "f", edits: [textEdit()])
  await client.closePaneSavingEdits("p")
  for _ in 0..<100 where !methods.contains(.paneClose) { await Task.yield() }

  #expect(client.problem != nil)
  #expect(methods.first == .fileWrite)
  #expect(methods.contains(.paneClose))
}

@MainActor @Test func closingAnEditorTabSendsWhatWasTypedAndPassesItsPlaceOn() async throws {
  let closed = try await closing(.editor, extraEditorPane: true)
  #expect(closed.editsAndCloses == [.fileWrite, .paneClose])
  #expect(closed.client.selectedPaneId == "q")
}

@MainActor @Test func closingAPaneThatRunsAProcessSendsOnlyTheClose() async throws {
  let closed = try await closing(.terminal, typing: false)
  #expect(closed.methods == [.paneClose])
}

/// A client that holds one document pane and its file, as it is while the close question shows.
@MainActor private func client(
  asking mode: PaneMode, dirty: Bool = false, conflicted: Bool = false
) throws -> EngineClient {
  let client = EngineClient(socket: "/tmp/pane-close-pending.sock")
  client.upsertWorkspace(workspace("repo"))
  try client.applyPaneCreated(
    PaneCreatedEvent(eventId: "1", at: "2026-12-23T12:00:00Z", pane: pane("p", mode: mode)))
  client.editorFiles["f"] = EditorFileView(
    file: file(path: "/repo/texts/essay.md", dirty: dirty, conflicted: conflicted))
  return client
}

@MainActor @Test func aDocumentWhoseSaveLandsOrConflictEndsIsClosedAsAsked() throws {
  for (mode, dirty, conflicted) in [(PaneMode.writing, true, false), (.editor, false, true)] {
    let client = try client(asking: mode, dirty: dirty, conflicted: conflicted)
    #expect(client.pendingClose(forPane: "p").question != nil, "\(mode)")
    client.editorFiles["f"] = EditorFileView(file: file(path: "/repo/texts/essay.md"))
    #expect(client.pendingClose(forPane: "p") == .close, "\(mode)")
  }
}

/// The writing pane's close button asks through the window, as every other close does.
@MainActor @Test func aTextSavedWhileItsCloseQuestionIsUpClosesOnce() throws {
  let client = try client(asking: .writing, dirty: true)
  var waiting: String? = "p"
  var closed: [String] = []
  let asked = try #require(client.pendingClose(forPane: "p").question)
  let question = QuestionPresentation.closing(asked, about: "p")
  #expect(question.keys(of: .confirm) == [.commandDelete], "unsaved text is not lost on Return")
  client.pendingClose(forPane: "p").settle(&waiting) { closed.append($0) }
  #expect(waiting == "p" && closed.isEmpty)

  client.editorFiles["f"] = EditorFileView(file: file(path: "/repo/texts/essay.md"))
  #expect(client.pendingClose(forPane: "p").question == nil, "the question goes")
  client.pendingClose(forPane: "p").settle(&waiting) { closed.append($0) }
  #expect(waiting == nil && closed == ["p"])
}

@MainActor @Test func aPaneThatWentAwayLeavesNothingToClose() throws {
  for mode in [PaneMode.terminal, .agent, .web, .writing, .editor] {
    let client = try client(asking: mode, dirty: true, conflicted: true)
    #expect(client.pendingClose(forPane: "p").question != nil, "\(mode)")
    client.removePane("p")
    #expect(client.pendingClose(forPane: "p") == .drop, "\(mode)")
  }
}

@MainActor @Test func aDocumentWhoseFileCannotBeReadIsNotClosedUnasked() throws {
  let client = try client(asking: .writing, dirty: true)
  client.editorFiles = [:]
  #expect(client.pendingClose(forPane: "p") == .drop)
}

@MainActor @Test(arguments: [PaneMode.terminal, .writing, .editor])
func closingAPaneAlreadyGoneSaysNothing(mode: PaneMode) async throws {
  let client = try client(asking: mode)
  client.requestStub = { _, _ in
    throw ClientFailure.remote(ErrorKind.not_found.rawValue, "Pane not found")
  }

  await client.closePaneSavingEdits("p")
  try await waitUntil { client.panes.isEmpty }

  #expect(client.problem == nil)
}

/// The answer is that of the close itself, whatever the pane is: the keyboard goes back by it.
@MainActor @Test(arguments: [PaneMode.terminal, .agent, .web, .writing, .editor])
func aRefusedCloseSaysThatThePaneIsStillThere(mode: PaneMode) async throws {
  let client = try client(asking: mode)
  client.requestStub = { _, _ in throw ClientFailure.remote("internal_error", "Engine failed") }
  #expect(await !client.closePaneSavingEdits("p"))
  #expect(client.problem != nil && client.panes.map(\.paneId) == ["p"])

  // The first try is lost and the second gets through.
  client.connected = true
  var (closes, stalls) = (0, 0)
  client.requestStub = { method, _ in
    if method == .paneClose { closes += 1 }
    if closes == 1 { throw ClientFailure.requestTimeout("close") }
    return .object([:])
  }
  #expect(await client.closePaneSavingEdits("p", stalled: { stalls += 1 }))
  #expect(closes == 2 && stalls == 1)
}

@MainActor @Test func aWorkspaceClosedElsewhereIsNeverClosedAgain() throws {
  // The engine publishes a `pane.closed` for each pane, then `workspace.closed`.
  let client = try client(asking: .terminal)
  try client.applyPaneCreated(
    PaneCreatedEvent(eventId: "2", at: "2026-12-23T12:00:01Z", pane: pane("q", mode: .agent)))
  var waiting: String? = "w"
  var closed: [String] = []
  func settle() {
    waiting.map { client.pendingClose(forWorkspace: $0) }?.settle(&waiting) { closed.append($0) }
  }

  settle()
  #expect(waiting == "w")
  client.removePane("p")
  settle()
  #expect(waiting == "w", "a pane is left, and the question with it")
  client.removePane("q")
  #expect(client.pendingClose(forWorkspace: "w") == .drop)
  settle()
  client.applyWorkspaceClosed(.object(["workspaceId": .string("w")]))
  #expect(client.pendingClose(forWorkspace: "w") == .drop)
  settle()
  #expect(waiting == nil && closed.isEmpty)
}

@MainActor @Test func eachPendingCloseIsClearedWhenItsOwnQuestionGoes() throws {
  let client = try client(asking: .terminal)
  client.upsertWorkspace(
    Workspace(workspaceId: "o", name: "other", path: "/other", layout: .object([:])))
  try client.applyPaneCreated(
    PaneCreatedEvent(
      eventId: "2", at: "2026-12-23T12:00:01Z",
      pane: pane("q", mode: .agent, workspace: "o")))
  var paneId: String? = "p"
  var workspaceId: String? = "o"
  var closed: [String] = []
  func settle() {
    paneId.map { client.pendingClose(forPane: $0) }?.settle(&paneId) { closed.append($0) }
    workspaceId.map { client.pendingClose(forWorkspace: $0) }?.settle(&workspaceId) {
      closed.append($0)
    }
  }

  settle()
  #expect(paneId == "p" && workspaceId == "o", "a question that stands keeps its id")
  client.removePane("p")
  settle()
  #expect(paneId == nil && workspaceId == "o")
  client.applyWorkspaceClosed(.object(["workspaceId": .string("o")]))
  settle()
  #expect(workspaceId == nil)
  #expect(closed.isEmpty)
}

@Test func aCloseStillToHappenRunsOnceAndClearsTheId() {
  var id: String? = "p"
  var closed: [String] = []
  PendingClose.close.settle(&id) { closed.append($0) }
  PendingClose.close.settle(&id) { closed.append($0) }
  #expect(id == nil && closed == ["p"])
}

@MainActor @Test func aPaneCloseInFlightIgnoresASecondCloseAndAllowsARetry() async throws {
  let client = try client(asking: .terminal)
  try await expectOneClose(.paneClose, key: EngineClient.closePaneKey("p"), of: client) {
    await client.closePaneSavingEdits("p")
  }
}

/// Typing in a file of the workspace while its close waits calls the close off; typing in another
/// workspace does not.
@MainActor @Test(arguments: [("f", false), ("g", false), ("h", true)])
func typingWhileAWorkspaceCloseWaitsKeepsThatWorkspaceOpen(
  typedFile: String, closes: Bool
) async throws {
  let client = EngineClient(socket: "/tmp/pane-close-typing-\(typedFile).sock")
  client.upsertWorkspace(workspace("repo"))
  client.upsertWorkspace(
    Workspace(workspaceId: "o", name: "other", path: "/other", layout: .object([:])))
  for (fileId, paneId, workspaceId) in [("f", "p", "w"), ("g", "q", "w"), ("h", "r", "o")] {
    var doc = file(path: "/repo/\(fileId).txt")
    (doc.fileId, doc.paneId, doc.workspaceId) = (fileId, paneId, workspaceId)
    client.editorFiles[fileId] = EditorFileView(file: doc)
  }
  connect(client)
  var finishFirst: CheckedContinuation<Void, Never>?
  var methods: [RequestMethod] = []
  client.requestStub = { method, params in
    methods.append(method)
    guard method == .fileWrite else { return .object([:]) }
    let fileId = params["fileId"].string ?? "f"
    if fileId == "f", finishFirst == nil {
      await withCheckedContinuation { finishFirst = $0 }
    }
    let doc = try #require(client.editorFiles[fileId]?.file)
    return try JsonValue.encoded(FileWriteResult(file: doc, changedLines: [0]))
  }

  client.enqueueEditorEdits(fileId: "f", edits: [textEdit()])
  try await waitUntil { finishFirst != nil }
  let closing = Task { await client.closeWorkspaceReportingFailure("w") }
  await Task.yield()
  await Task.yield()
  client.enqueueEditorEdits(fileId: typedFile, edits: [textEdit()])
  finishFirst?.resume()

  #expect(await closing.value == closes)
  #expect(methods.contains(.workspaceClose) == closes)
  #expect(client.problem == nil)
}

@MainActor @Test func aWorkspaceCloseInFlightIgnoresASecondCloseAndAllowsARetry() async throws {
  let client = EngineClient(socket: "/tmp/pane-close-workspace-in-flight.sock")
  client.upsertWorkspace(workspace("repo"))
  try await expectOneClose(.workspaceClose, key: EngineClient.closeWorkspaceKey("w"), of: client) {
    await client.closeWorkspaceReportingFailure("w")
  }
}

/// One request while the first close waits, and another one after it failed.
@MainActor private func expectOneClose(
  _ request: RequestMethod, key: String, of client: EngineClient,
  close: @escaping @MainActor () async -> Bool
) async throws {
  var finish: CheckedContinuation<Void, Never>?
  var closes = 0
  client.requestStub = { method, _ in
    if method == request { closes += 1 }
    await withCheckedContinuation { finish = $0 }
    throw ClientFailure.remote("internal_error", "Engine failed")
  }
  let first = Task { await close() }
  try await waitUntil { finish != nil }
  #expect(client.actionsInFlight.contains(key))
  #expect(await close())
  #expect(closes == 1 && client.problem == nil)

  finish?.resume()
  #expect(await !first.value)
  #expect(!client.actionsInFlight.contains(key))

  client.requestStub = { method, _ in
    if method == request { closes += 1 }
    return .object([:])
  }
  #expect(await close())
  #expect(closes == 2)
}
