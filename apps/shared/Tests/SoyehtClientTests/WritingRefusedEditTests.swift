#if os(macOS)
  import SoyehtProtocol
  import Testing

  @testable import SoyehtClient

  // A writing pane gives up an edit the engine refuses and shows the engine's text. Left on screen,
  // the refused letter hides that it is not in the file, and moves the place of every key after it.

  /// "abc" is in the file, and the engine refuses the next key.
  @MainActor private func paneRefusing(
    _ error: ErrorKind, _ kind: WritingSurfaceKind = .text
  ) async throws -> WritingSurface {
    let pane = try WritingSurface("", kind)
    pane.engine.client.disconnect()
    try await pane.engine.connect()
    pane.engine.client.panes[0].mode = .writing
    try pane.type("abc")
    try await pane.settle()
    pane.engine.client.problem = nil
    pane.engine.refusal = .remote(error.rawValue, "no")
    try pane.type("d")
    return pane
  }

  /// The page read again is of the revision the view shows already. So it is after every refusal
  /// but `stale_version` and `not_found`: `disk_full`, `internal_error`, `invalid_params`,
  /// `unauthorized`, `forbidden_role` and `idempotency_conflict`.
  @MainActor @Test(arguments: WritingSurfaceKind.allCases)
  func aRefusedLetterLeavesTheScreenAndTheNextKeyLandsWhereItIsSeen(
    kind: WritingSurfaceKind
  ) async throws {
    let pane = try await paneRefusing(.disk_full, kind)
    try await pane.settle()
    #expect(pane.engine.client.problem != nil)
    #expect(pane.source == "abc")
    #expect(pane.caret == [0, 3])

    pane.engine.refusal = nil
    try pane.type("e")
    try await pane.settle()
    #expect(pane.engine.text == "abce")
    #expect(pane.source == "abce")
  }

  @MainActor @Test(arguments: WritingSurfaceKind.allCases)
  func noKeyIsTakenWhileTheRefusedLetterIsOnScreen(kind: WritingSurfaceKind) async throws {
    let pane = try await paneRefusing(.disk_full, kind)
    let client = pane.engine.client
    try await until { client.editorWriteTasks["file-1"] == nil }
    pane.engine.refusal = nil
    #expect(try !pane.takes("e"), "the page is being read")
    try await until { pane.engine.isSettled }
    #expect(try !pane.takes("e"), "the page came and is not drawn")

    try pane.draw()
    #expect(try pane.takes("e"))
    try await pane.settle()
    #expect(pane.engine.text == "abce")
  }

  /// The text changed elsewhere: the page read again is of another revision.
  @MainActor @Test func aRefusalThatMovesTheRevisionShowsTheNewText() async throws {
    let pane = try await paneRefusing(.stale_version)
    try await until { pane.engine.client.problem != nil }
    pane.engine.refusal = nil
    try pane.engine.truncate(to: 1)
    try await pane.settle()
    #expect(pane.source == "abc")
    try pane.type("e")
    try await pane.settle()
    #expect(pane.engine.text == "abce")
  }

  /// The engine does not have the file any more, so no page takes the refused letter away.
  @MainActor @Test func aPaneWithNoPageToReadStopsUntilOneIsRead() async throws {
    let pane = try await paneRefusing(.not_found)
    let client = pane.engine.client
    let paused = "Open file not found. \(ClientPolicy.editorEditsPaused)"
    pane.engine.beforeRead = { _ in
      throw ClientFailure.remote(ErrorKind.not_found.rawValue, "Open file not found")
    }
    try await until { client.problem == paused }
    #expect(client.editorFiles["file-1"]?.headerStatus == .notSaved)
    try pane.draw()
    #expect(pane.source == "abcd")

    // The person closed the message: the next key brings it back.
    client.problem = nil
    #expect(try !pane.takes("e"))
    #expect(client.problem == paused)
    #expect(!client.hasUnacknowledgedEdits("file-1"))

    (pane.engine.beforeRead, pane.engine.refusal) = (nil, nil)
    client.disconnect()
    try await pane.engine.connect()
    try await until { client.problem == nil }
    #expect(client.editorFiles["file-1"]?.headerStatus != .notSaved)
    try await pane.takesTheNextKeyAfterABC()
  }

  /// The read gets no answer: a key waits in silence until the read ends, and is told then.
  @MainActor @Test func aPaneWhosePageDoesNotComeSaysThatTypingIsPaused() async throws {
    let pane = try await paneRefusing(.disk_full)
    let client = pane.engine.client
    let paused = "The engine did not respond in time. \(ClientPolicy.editorEditsPaused)"
    let read = HeldRead()
    pane.engine.beforeRead = { _ in
      try await read.hold()
      throw ClientFailure.timeout
    }
    try await until { read.isAsked }
    // The read has no answer yet, and the refused letter is still on screen.
    #expect(client.editorFiles["file-1"]?.headerStatus == .notSaved)
    client.problem = nil
    #expect(try !pane.takes("e"))
    #expect(client.problem == nil)
    read.resume()
    try await until { client.problem == paused }

    // It is asked for again by itself.
    (pane.engine.beforeRead, pane.engine.refusal) = (nil, nil)
    try await until { client.problem == nil }
    try await pane.takesTheNextKeyAfterABC()
  }

  @MainActor @Test func aKeyWithoutAConnectionIsToldToo() async throws {
    let pane = try await paneRefusing(.disk_full)
    let client = pane.engine.client
    try await until { client.editorWriteTasks["file-1"] == nil }
    client.disconnect()
    client.problem = nil
    #expect(try !pane.takes("e"))
    #expect(client.problem?.hasSuffix(ClientPolicy.editorEditsPaused) == true)
    pane.engine.refusal = nil
    try await pane.engine.connect()
    try await until { client.problem == nil }
    try await pane.takesTheNextKeyAfterABC()
  }

  /// Typed text still waits, so the page is not read. The next reload is not taken for one that is
  /// on its way.
  @MainActor @Test func aReloadThatReadsNothingLeavesNoTask() async throws {
    let pane = try WritingSurface("abc", .text)
    let client = pane.engine.client
    pane.engine.refusal = .timeout
    try pane.type("d")
    try await until { client.editorWriteQueues["file-1"]?.halt == .unanswered }
    let reads = pane.engine.reads

    client.scheduleEditorReload("file-1")
    try await until { client.editorRefreshTasks["file-1"] == nil }
    #expect(client.hasUnacknowledgedEdits("file-1"))
    #expect(pane.engine.reads == reads)
  }

  /// The editor pane and the writing pane say it with the same line.
  @Test(arguments: [("No such file", "No such file. Go on."), ("Stop.", "Stop. Go on.")])
  func theReasonOfAPauseEndsAsASentence(reason: String, line: String) {
    #expect(EditorEditRefusal.paused(reason, "Go on.") == line)
  }

  extension WritingSurface {
    @MainActor fileprivate func takesTheNextKeyAfterABC() async throws {
      try await settle()
      #expect(source == "abc")
      try type("e")
      try await settle()
      #expect(engine.text == "abce")
    }
  }
#endif
