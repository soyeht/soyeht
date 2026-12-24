#if os(macOS)
  import Foundation
  import SoyehtProtocol
  import Testing

  @testable import SoyehtClient

  /// What is typed while the engine is away, against the real one: that the revision of a file
  /// outlives the engine's process is a rule of the engine, which a stub would only repeat.
  @MainActor @Test func whatIsTypedWhileTheEngineIsStoppedIsInTheFileWhenItIsBack() async throws {
    guard let (fixture, client, observer, file, fileId) = try await openNotes() else { return }
    defer { fixture.tearDown(client, observer) }
    let revision = client.editorFiles[fileId]?.file.revision
    #expect(client.problem == nil)

    fixture.engine?.terminate()
    fixture.engine?.waitUntilExit()
    try await until { !client.connected }
    client.type("!", after: 3, in: fileId)
    client.type("?", after: 4, in: fileId)
    #expect(client.shownText(fileId) == ["one!?", "two", ""])
    #expect(client.editorFiles[fileId]?.headerStatus == .unsaved)
    #expect(client.problem == nil)

    fixture.engine = try fixture.launch(fixture.engineProgram)
    try await until { client.connected && !client.hasUnacknowledgedEdits(fileId) }
    // The first answer is one revision after the one the edit was typed on, before the restart.
    #expect(client.editorFiles[fileId]?.refusal == nil)
    #expect(
      client.editorFiles[fileId]?.file.revision
        == revision.flatMap(UInt64.init).map { "\($0 + 1)" })
    try await until { client.editorFiles[fileId]?.headerStatus == .saved }
    #expect(try String(contentsOf: file, encoding: .utf8) == "one!?\ntwo\n")
    #expect(client.shownText(fileId) == ["one!?", "two", ""])
    #expect(client.problem == nil)
  }

  /// The engine takes a write and its answer never reaches the client: the connection ends
  /// unread. The same edit on the next connection is answered from its receipt, before and after
  /// the engine starts over, and is in the file once. The receipt is matched by everything the
  /// request says, who made it included, so this client is the same one after a reconnection.
  @MainActor @Test(arguments: [false, true])
  func anEditTheEngineTookWhoseAnswerNeverCameIsInTheFileOnce(engineRestarts: Bool) async throws {
    guard let (fixture, client, observer, file, fileId) = try await openNotes() else { return }
    defer { fixture.tearDown(client, observer) }
    let actor = try #require(client.connectionActor)

    client.stop()
    client.type("!", after: 3, in: fileId)
    let queue = try #require(client.editorWriteQueues[fileId])
    let edit = try #require(queue.next)
    let write = FileWriteParams(
      fileId: fileId, baseRevision: queue.base, edits: edit.edits,
      author: FileAuthor(actor: actor, name: "you"), idempotencyKey: edit.key)
    try await sendAndLeave(write, as: client)
    let base = try #require(UInt64(queue.base))
    let taken = "\(base + 1)"
    try await until { observer.editorFiles[fileId]?.file.revision == taken }

    if engineRestarts {
      fixture.engine?.terminate()
      fixture.engine?.waitUntilExit()
      try await until { !observer.connected }
      fixture.engine = try fixture.launch(fixture.engineProgram)
      try await until { observer.connected }
    }
    client.start()
    try await until { client.connected && !client.hasUnacknowledgedEdits(fileId) }
    #expect(client.connectionActor?.client == actor.client)
    #expect(client.connectionActor?.role == actor.role)
    #expect(client.connectionActor?.deviceId == actor.deviceId)
    #expect(client.editorFiles[fileId]?.refusal == nil)
    #expect(client.editorFiles[fileId]?.file.revision == taken)

    client.type("?", after: 4, in: fileId)
    try await until {
      client.editorFiles[fileId]?.headerStatus == .saved && !client.hasUnacknowledgedEdits(fileId)
    }
    #expect(try String(contentsOf: file, encoding: .utf8) == "one!?\ntwo\n")
    // On a connection that is up the page is read again shortly after the typing stops.
    try await until { client.shownText(fileId) == ["one!?", "two", ""] }
    #expect(client.problem == nil)
  }

  /// Sends one write on a connection of its own and ends it without reading the answer.
  @MainActor private func sendAndLeave(
    _ write: FileWriteParams, as client: EngineClient
  ) async throws {
    let wire = client.makeWire()
    defer { wire.close() }
    func call(_ id: String, _ method: RequestMethod, _ params: JsonValue) -> JsonValue {
      .object([
        "jsonrpc": .string("2.0"), "id": .string(id), "method": .string(method.rawValue),
        "params": params,
      ])
    }
    try await wire.open()
    _ = try await wire.next()
    try await wire.send(call("1", .hello, .encoded(client.helloParams)))
    let welcome = try JSONDecoder().decode(JsonValue.self, from: await wire.next().payload)
    _ = try welcome["result"].decoded(Welcome.self)
    try await wire.send(call("2", .fileWrite, .encoded(write)))
  }

  /// The file changed while this client was away, and another client saw the engine take the change
  /// before this one is back, so what was typed here is an edit of a text the engine has not got.
  @MainActor @Test func whatWasTypedOnATextThatChangedStaysHereAndOffTheDisk() async throws {
    guard let (fixture, client, observer, file, fileId) = try await openNotes() else { return }
    defer { fixture.tearDown(client, observer) }

    client.stop()
    client.type("!", after: 3, in: fileId)
    let revision = observer.editorFiles[fileId]?.file.diskRevision
    try "theirs\n".write(to: file, atomically: true, encoding: .utf8)
    try await until { observer.editorFiles[fileId]?.file.diskRevision != revision }
    client.start()
    try await until { client.editorFiles[fileId]?.refusal != nil }

    #expect(client.shownText(fileId) == ["one!", "two", ""])
    #expect(client.editorFiles[fileId]?.headerStatus == .notSaved)
    #expect(try String(contentsOf: file, encoding: .utf8) == "theirs\n")
    try await client.discardRefusedEditorEdits(fileId)
    #expect(client.shownText(fileId) == ["theirs", ""])
    #expect(client.editorFiles[fileId]?.headerStatus == .saved)
  }

  /// Another writer changes the line and the engine saves it; a key is typed on the old line before
  /// its page is read again. The place it names is of the old line.
  @MainActor @Test func aKeyThatRacesASavedChangeIsNotPutInAnotherPlace() async throws {
    guard let (fixture, client, observer, _, fileId) = try await openNotes() else { return }
    defer { fixture.tearDown(client, observer) }
    let before = try #require(client.editorFiles[fileId]?.file)
    let replaced = try await observer.replaceInEditorFile(
      fileId, query: EditorFindOptions().query("one"), replacement: "not one", range: nil)
    #expect(replaced.replaced == 1)
    try await observer.saveEditorFile(fileId)
    try await until { client.editorFiles[fileId]?.file.revision != before.revision }
    // The page is not read yet.
    #expect(client.shownText(fileId) == ["one", "two", ""])
    client.type("!", after: 3, in: fileId)
    await client.settleEditorWrites(fileId)

    let engine = try await observer.previewEditorFile(fileId: fileId, source: .buffer)
    #expect(engine.lines.map(\.text) == ["not one", "two", ""])
    #expect(client.shownText(fileId) == ["one!", "two", ""])
    #expect(client.editorFiles[fileId]?.takesEdits == false)
  }

  /// Every answer is written twice on a real wire: the second is nobody's, so the edits after it
  /// go on from the revision of the first.
  @MainActor @Test func anAnswerThatArrivesTwiceIsTakenOnce() async throws {
    let client = EngineClient(socket: "")
    let link = try await Link(answer: { _ in nil }, channel: client.channel)
    defer { link.stop() }
    let applier = Task { await client.apply(link.queue, from: link.wire) }
    client.connected = true
    client.connectionActor = Actor(role: .human_local, client: "test")
    let file = { (revision: Int) in
      FileDocument(
        fileId: "f", paneId: "p", workspaceId: "w", path: "a.txt", language: .plain_text,
        revision: "\(revision)", diskRevision: "1", lineCount: 1, byteCount: "1",
        dirty: revision > 1, conflicted: false, watching: true)
    }
    client.editorFiles["f"] = EditorFileView(file: file(1))
    client.type("a", after: 0, in: "f")
    client.type("b", after: 1, in: "f")
    for taken in 1...2 {
      try await until { link.server.requests.count == taken }
      let request = try #require(link.server.requests.last)
      #expect(request.params["baseRevision"].string == "\(taken)")
      let result = try JsonValue.encoded(FileWriteResult(file: file(taken + 1), changedLines: []))
      let answer = JsonValue.object([
        "jsonrpc": .string("2.0"), "id": .string(request.id), "result": result,
      ])
      try link.server.push(json: [answer, answer])
    }
    await client.settleEditorWrites("f")
    #expect(!client.hasUnacknowledgedEdits("f"))
    #expect(client.editorFiles["f"]?.file.revision == "3")
    #expect(client.editorFiles["f"]?.refusal == nil)
    #expect(client.connected && client.problem == nil)
    #expect(link.server.requests.count == 2)
    link.queue.finish()
    await applier.value
  }

  /// The engine with a file of two lines open, as saved, in `client` and in a second client that
  /// watches it. The second one opens it: opening selects the pane, which starts requests nobody
  /// waits for, and one that a stopped engine cuts off is told. `client` has asked for nothing but
  /// the page when it gets the pane. Nil when the engine was not built.
  @MainActor private func openNotes() async throws -> (
    fixture: EngineFixture, client: EngineClient, observer: EngineClient, file: URL, fileId: String
  )? {
    guard let fixture = EngineFixture() else { return nil }
    let client = EngineClient(socket: fixture.socketPath)
    let observer = EngineClient(socket: fixture.socketPath)
    do {
      try await fixture.startAndConnect(client)
      let file = fixture.directory.appendingPathComponent("notes.txt")
      try "one\ntwo\n".write(to: file, atomically: true, encoding: .utf8)
      observer.start()
      try await until { observer.connected }
      _ = try await observer.createTerminalPane(directory: fixture.directory.path)
      let workspaceId = try #require(observer.selectedPane?.workspaceId)
      let opened = try await observer.openEditorFile(workspaceId: workspaceId, path: "notes.txt")
      let fileId = opened.file.fileId
      try await until { client.editorFiles[fileId] != nil }
      try await client.readEditorFile(fileId: fileId, fromLine: 0, lineCount: 100)
      client.selectedPaneId = opened.pane.paneId
      return (fixture, client, observer, file, fileId)
    } catch {
      fixture.tearDown(client, observer)
      throw error
    }
  }

  extension EngineClient {
    fileprivate func type(_ text: String, after column: UInt32, in fileId: String) {
      let caret = TextPosition(line: 0, column: column)
      enqueueEditorEdits(
        fileId: fileId, edits: [TextEdit(range: TextRange(start: caret, end: caret), text: text)])
    }

    fileprivate func shownText(_ fileId: String) -> [String]? {
      editorFiles[fileId]?.viewport?.lines.map(\.text)
    }
  }
#endif
