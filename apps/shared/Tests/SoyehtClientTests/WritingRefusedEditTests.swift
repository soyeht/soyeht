#if os(macOS)
  import SoyehtProtocol
  import Testing

  @testable import SoyehtClient

  // A writing pane gives up an edit the engine refuses and shows the engine's text. Left on screen,
  // the refused letter hides that it is not in the file, and moves the place of every key after it.
  // Text typed on a file that changed meanwhile can be an hour of work: it stays, and typing
  // pauses.

  /// `document` is in a writing pane, with the caret at its end.
  @MainActor private func writingPane(
    of document: String, _ kind: WritingSurfaceKind, onPhone: Bool = false
  ) async throws -> WritingSurface {
    let pane = try WritingSurface(document, kind, onPhone: onPhone)
    pane.engine.mode = .writing
    pane.engine.client.disconnect()
    try await pane.engine.connect()
    return pane
  }

  /// "abc" is in the file.
  @MainActor private func writingPane(
    _ kind: WritingSurfaceKind, onPhone: Bool = false
  ) async throws -> WritingSurface {
    let pane = try await writingPane(of: "", kind, onPhone: onPhone)
    try pane.type("abc")
    try await pane.settle()
    pane.engine.client.problem = nil
    return pane
  }

  /// "abc" is in the file, and the engine refuses the next key.
  @MainActor func paneRefusing(
    _ error: ErrorKind, _ kind: WritingSurfaceKind = .text
  ) async throws -> WritingSurface {
    let pane = try await writingPane(kind)
    pane.engine.refusal = .remote(error.rawValue, "no")
    try pane.type("d")
    return pane
  }

  /// "abc" is in the file, " and more" was typed after the connection ended, and another program
  /// wrote the file before the next one. The iPhone shows no pane without a connection, so there
  /// it was typed right before, and never sent.
  @MainActor private func paneWithTextTypedOnAnotherFile(
    _ kind: WritingSurfaceKind, onPhone: Bool = false
  ) async throws -> (pane: WritingSurface, client: EngineClient) {
    let pane = try await writingPane(kind, onPhone: onPhone)
    let client = pane.engine.client
    try await client.loadWritingStructure(fileId: "file-1")
    if !onPhone { client.disconnect() }
    try pane.type(" and more")
    if onPhone { client.disconnect() }
    pane.engine.change(to: "theirs")
    try await pane.engine.connect()
    try await until { pane.engine.view?.refusal != nil }
    try pane.draw()
    return (pane, client)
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

  /// Text typed without a connection on a file another program wrote meanwhile stays on screen, to
  /// be copied, and only the button that discards it loads the file's.
  @MainActor @Test(arguments: WritingSurfaceKind.allCases, [false, true])
  func whatWasTypedOnAFileThatChangedStaysUntilItIsDiscarded(
    kind: WritingSurfaceKind, onPhone: Bool
  ) async throws {
    let (pane, client) = try await paneWithTextTypedOnAnotherFile(kind, onPhone: onPhone)
    func structure() -> String? {
      client.writingDocuments["file-1"]?.structure?.document.file.revision
    }
    let kept = structure()
    #expect(pane.source == "abc and more")
    // What a pane that is made again shows, as the one of the iPhone is.
    #expect(pane.engine.view?.viewport?.lines.map(\.text) == ["abc and more"])
    #expect(pane.engine.text == "theirs")
    #expect(client.problem == nil, "the pane says it, not an alert")
    let said = "\(ClientPolicy.editorEditsStale) \(ClientPolicy.editorEditsPaused)"
    let paused = try #require(pane.engine.view.flatMap(client.editorPauseText))
    #expect(WritingDisplayText.footnote(nil, of: nil, paused: paused) == said)

    // A close asks first, and names the file that loses them.
    #expect(client.closeConfirmation(forPane: "pane-1")?.losingEditsIn == ["file-1"])

    // A reload, as of a pane that is chosen again, takes nothing away.
    client.scheduleEditorReload("file-1")
    try await until { client.editorRefreshTasks["file-1"] == nil }
    try pane.draw()
    #expect(pane.source == "abc and more")
    // Nor does the structure of the file's text come over the text on screen.
    #expect(kept != nil && kept != "\(pane.engine.revision)")
    try await client.loadWritingStructure(fileId: "file-1")
    #expect(structure() == kept)
    // The font can be changed. A beat, of a text that is not on screen, cannot.
    try await client.setWritingPreferences(fileId: "file-1", font: .sans)
    #expect(structure() == kept)
    let put = await #expect(throws: ClientFailure.self) {
      try await client.putWritingBeat(
        fileId: "file-1", title: "Beat", body: "", category: .story, order: 0)
    }
    let deleted = await #expect(throws: ClientFailure.self) {
      try await client.deleteWritingBeat(fileId: "file-1", beatId: "beat-1")
    }
    #expect([put, deleted].map { $0?.localizedDescription } == [said, said])
    // Undo would take back what is under the text on screen, so the engine is not asked.
    await client.replayWritingHistory("file-1", .undo)?.value
    #expect(pane.engine.replays.isEmpty)
    #expect(client.problem == ClientPolicy.editorEditsHeld)

    client.discardOffer(in: pane.engine.view)?()
    #expect(pane.engine.view?.asksToDiscard == true)
    client.answerDiscardQuestion(in: "file-1", discards: false)
    #expect(pane.engine.view?.takesEdits == false)
    client.discardOffer(in: pane.engine.view)?()
    #expect(pane.engine.view?.asksToDiscard == true)
    client.answerDiscardQuestion(in: "file-1", discards: true)
    try await until { pane.engine.view?.takesEdits == true }
    // The text is the file's now, and its structure is asked for at once.
    #expect(client.writingCounts.isAsking("file-1") || structure() == "\(pane.engine.revision)")
    try await pane.settle()
    #expect(pane.source == "theirs")
    try await until { structure() == "\(pane.engine.revision)" }
    try pane.type("!")
    try await pane.settle()
    #expect(pane.engine.text.contains("!") && pane.engine.text == pane.source)
  }

  /// Another writer changes the text while the person types, connected. The key goes on its line
  /// when it is sure which one that is, and pauses the pane when it is not.
  @MainActor @Test(arguments: WritingSurfaceKind.allCases, [true, false])
  func aKeyOnATextThatChangedGoesOnItsLineOrPausesThePane(
    kind: WritingSurfaceKind, isSure: Bool
  ) async throws {
    let pane = try await writingPane(of: "one\ntwo\nthree", kind)
    let (engine, client) = (pane.engine, pane.engine.client)
    try pane.draw()
    let theirs = isSure ? "zero\none\ntwo\nthree" : "one\ntwo\nother"
    engine.change(to: theirs)
    try pane.type("!")
    guard isSure else {
      try await until { engine.view?.refusal != nil }
      try pane.draw()
      let said = engine.view.flatMap(client.editorPauseText)
      #expect(said?.hasPrefix(ClientPolicy.editorEditsStale) == true)
      #expect(pane.source == "one\ntwo\nthree!")
      #expect(engine.text == theirs)
      #expect(client.problem == nil, "the pane says it, not an alert")
      return
    }
    try await pane.settle()
    #expect(engine.view?.takesEdits == true)
    try pane.type("?")
    try await pane.settle()
    #expect(engine.text == "zero\none\ntwo\nthree!?")
    #expect(pane.source == engine.text)
    #expect(pane.caret == [3, 7])
    #expect(client.problem == nil)
  }

  /// Without a structure a screenplay and a presentation show nothing, so the engine is asked.
  @MainActor @Test func aPausedPaneThatHasNoStructureAsksForOne() async throws {
    let (pane, client) = try await paneWithTextTypedOnAnotherFile(.screenplay)
    client.writingDocuments["file-1"]?.structure = nil
    let structure = try await client.loadWritingStructure(fileId: "file-1")
    #expect(structure?.document.file.revision == "\(pane.engine.revision)")
  }

  /// The person confirms twice while the file is read slowly, and types after the first one is
  /// done: the second gives up nothing of that, also when it is refused as well.
  @MainActor @Test(arguments: [false, true])
  func aSecondDiscardTakesNothingTypedAfterTheFirst(isRefusedAgain: Bool) async throws {
    let (pane, client) = try await paneWithTextTypedOnAnotherFile(.text)
    let read = HeldRead()
    pane.engine.beforeRead = { _ in try await read.hold() }
    let second = Task { try await client.discardRefusedEditorEdits("file-1") }
    try await until { read.isAsked }
    pane.engine.beforeRead = nil
    try await client.discardRefusedEditorEdits("file-1")
    try pane.draw()
    #expect(pane.source == "theirs")

    if isRefusedAgain {
      pane.engine.change(to: "changed")
      try pane.type("!")
      try await until { pane.engine.view?.refusal != nil }
      read.resume()
      try await second.value
      try pane.draw()
      #expect(pane.engine.view?.takesEdits == false)
      #expect(pane.source == "theirs!")
      return
    }
    // The letter waits for the engine when the slow read ends.
    pane.engine.refusal = .timeout
    try pane.type("!")
    read.resume()
    try await second.value
    #expect(client.hasUnacknowledgedEdits("file-1"))
    pane.engine.refusal = nil
    try await until { !client.hasUnacknowledgedEdits("file-1") }
    #expect(pane.engine.text.contains("!"))
  }

  /// The text view of the Mac is only read then, and its text can still be selected, to be copied.
  @MainActor @Test func aPausedTextCanStillBeSelected() async throws {
    let (pane, _) = try await paneWithTextTypedOnAnotherFile(.text)
    let textView = HostFileTextView(usingTextLayoutManager: false)
    textView.string = pane.source
    textView.takeEdits(as: try #require(pane.engine.view))
    #expect(!textView.isEditable)
    #expect(textView.isSelectable)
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
    let paused = "\(ClientPolicy.requestNotAnswered) \(ClientPolicy.editorEditsPaused)"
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
