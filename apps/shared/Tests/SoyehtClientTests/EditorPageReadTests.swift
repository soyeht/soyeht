#if os(macOS)
  import SoyehtProtocol
  import Testing

  @testable import SoyehtClient

  /// An engine whose answers wait for the test, which says what is answered and in what order.
  @MainActor private final class HeldEngine {
    struct Call {
      let method: RequestMethod
      let params: JsonValue
      let answer: CheckedContinuation<JsonValue, any Error>
    }

    let client = EngineClient(socket: "/tmp/sn-editor-held/engine.sock")
    private var calls: [Call] = []
    /// Every page asked for so far, answered or not.
    private(set) var reads = 0

    init() {
      client.connected = true
      client.connectionActor = Actor(role: .human_local, client: "test")
      client.requestStub = { [weak self] method, params in
        try await withCheckedThrowingContinuation { answer in
          if method == .fileRead { self?.reads += 1 }
          self?.calls.append(Call(method: method, params: params, answer: answer))
        }
      }
      client.acceptEditorRead(largeFilePage(total: 20_000, from: 0))
    }

    var shownFrom: UInt32? { client.editorFiles["file-1"]?.viewport?.fromLine }
    var lines: UInt32? { client.editorFiles["file-1"]?.file.lineCount }
    var revision: String? { client.editorFiles["file-1"]?.file.revision }

    /// The oldest waiting request of `method`, once one waits.
    func next(_ method: RequestMethod) async throws -> Call {
      try await until { self.calls.contains { $0.method == method } }
      let index = try #require(calls.firstIndex { $0.method == method })
      return calls.remove(at: index)
    }

    /// `asked` is the line the read named, when the file is by now too short for it.
    func answer(
      _ read: Call, from: UInt32, total: UInt32 = 20_000, asked: UInt32? = nil,
      revision: String = "3"
    ) throws {
      #expect(read.params["fromLine"].int == Int(asked ?? from))
      var page = largeFilePage(total: total, from: from)
      page.file.revision = revision
      read.answer.resume(returning: try .encoded(page))
    }

    /// Answers the next read, which must be of the page from `from`.
    func answerRead(from: UInt32, total: UInt32 = 20_000, revision: String = "3") async throws {
      try answer(try await next(.fileRead), from: from, total: total, revision: revision)
    }

    func answerWrite() async throws {
      var file = largeFilePage(total: 20_000, from: 0).file
      file.revision = "4"
      try await next(.fileWrite).answer.resume(
        returning: try .encoded(FileWriteResult(file: file, changedLines: [0])))
    }

    func type() {
      client.enqueueEditorEdits(fileId: "file-1", edits: [edit])
    }

    var edit: TextEdit {
      let caret = TextPosition(line: 0, column: 0)
      return TextEdit(range: SoyehtProtocol.TextRange(start: caret, end: caret), text: "x")
    }

    /// The engine says another writer changed the file, which schedules the reload.
    func changeOnDisk() throws {
      try client.applyEditorEvent(
        .fileChangedOnDisk,
        try .encoded(
          FileChangedOnDiskEvent(
            eventId: 1, at: "", fileId: "file-1", diskRevision: 4, changedLines: [])))
    }

    /// Lets what was just answered run to wherever it waits next.
    func settle() async {
      for _ in 0..<200 { await Task.yield() }
    }
  }

  @MainActor @Test func aReloadAnsweredAfterGoToLineDoesNotBringTheOldPageBack() async throws {
    let engine = HeldEngine()
    try engine.changeOnDisk()
    let old = try await engine.next(.fileRead)
    let goTo = Task { try await engine.client.goToEditorLine("file-1", line: 19_998) }
    try await engine.answerRead(from: 19_498)
    try await goTo.value
    try engine.answer(old, from: 0)
    // The reload is still owed: it asks again, for the page now shown.
    try await engine.answerRead(from: 19_498, revision: "4")
    try await until { engine.revision == "4" }
    #expect(engine.shownFrom == 19_498)
    #expect(engine.reads == 3)
  }

  /// A change reported while the page is read asks for the page again.
  @MainActor @Test func aChangeReportedWhileGoToLineReadsAsksForItsPageAgain() async throws {
    let engine = HeldEngine()
    let goTo = Task { try await engine.client.goToEditorLine("file-1", line: 19_998) }
    let first = try await engine.next(.fileRead)
    try engine.changeOnDisk()
    let reload = try await engine.next(.fileRead)
    try engine.answer(first, from: 19_498)
    let again = try await engine.next(.fileRead)
    #expect(engine.shownFrom == 0)
    try engine.answer(reload, from: 0)
    await engine.settle()
    try engine.answer(again, from: 19_498, revision: "4")
    try await goTo.value
    #expect(engine.shownFrom == 19_498)
    #expect(engine.revision == "4")
  }

  @MainActor @Test func aKeyTypedWhileTheNextPageIsReadIsNotTakenOffTheScreen() async throws {
    let engine = HeldEngine()
    let load = Task {
      try await engine.client.loadEditorViewport(fileId: "file-1", fromLine: 1_500)
    }
    let first = try await engine.next(.fileRead)
    engine.type()
    try engine.answer(first, from: 1_500)
    await engine.settle()
    // The answer does not hold the key, so the page on screen stays.
    #expect(engine.shownFrom == 0)
    try await engine.answerWrite()
    try await engine.answerRead(from: 1_500, revision: "4")
    try await load.value
    #expect(engine.shownFrom == 1_500)
  }

  @MainActor @Test func theLaterOfTwoPageRequestsWinsAndTheEarlierGivesUp() async throws {
    let engine = HeldEngine()
    let scroll = Task {
      try await engine.client.loadEditorViewport(fileId: "file-1", fromLine: 1_500)
    }
    let first = try await engine.next(.fileRead)
    let goTo = Task { try await engine.client.goToEditorLine("file-1", line: 19_998) }
    let second = try await engine.next(.fileRead)
    try engine.answer(first, from: 1_500)
    await engine.settle()
    // Asked again, each would overtake the other for ever.
    #expect(engine.reads == 2)
    #expect(engine.shownFrom == 0)
    try engine.answer(second, from: 19_498)
    try await goTo.value
    try await scroll.value
    #expect(engine.shownFrom == 19_498)
    #expect(engine.reads == 2)
  }

  @MainActor @Test func aLineWhosePageLostToALaterOneDoesNotMoveTheCaretLater() async throws {
    let engine = HeldEngine()
    let goTo = Task { try await engine.client.goToEditorLine("file-1", line: 19_998) }
    let first = try await engine.next(.fileRead)
    let scroll = Task {
      try await engine.client.loadEditorViewport(fileId: "file-1", fromLine: 1_500)
    }
    let second = try await engine.next(.fileRead)
    try engine.answer(first, from: 19_498)
    try await goTo.value
    #expect(engine.client.editorNavigationTarget == nil)
    try engine.answer(second, from: 1_500)
    try await scroll.value
    #expect(engine.shownFrom == 1_500)
  }

  /// Another writer moved the file on and the reload has not fired: the read must not be one the
  /// engine refuses, and the reload stays.
  @MainActor @Test func aPageReadOfAFileSomeoneElseChangedShowsTheChange() async throws {
    let engine = HeldEngine()
    try engine.changeOnDisk()
    let load = Task {
      try await engine.client.loadEditorViewport(fileId: "file-1", fromLine: 1_500)
    }
    let read = try await engine.next(.fileRead)
    #expect(read.params["revision"].string == nil)
    try engine.answer(read, from: 1_500, revision: "4")
    try await load.value
    #expect(engine.revision == "4")
    try await engine.answerRead(from: 1_500, revision: "4")
    #expect(engine.shownFrom == 1_500)
  }

  @MainActor @Test func aRefusedPageReadLeavesTheReloadThatWasDue() async throws {
    let engine = HeldEngine()
    try engine.changeOnDisk()
    let load = Task {
      try await engine.client.loadEditorViewport(fileId: "file-1", fromLine: 1_500)
    }
    try await engine.next(.fileRead).answer.resume(throwing: ClientFailure.timeout)
    await #expect(throws: ClientFailure.self) { try await load.value }
    try await engine.answerRead(from: 0, revision: "4")
    try await until { engine.revision == "4" }
  }

  @MainActor @Test func aRefusedPageReadOvertakenByAKeyIsAskedAgain() async throws {
    let engine = HeldEngine()
    let load = Task {
      try await engine.client.loadEditorViewport(fileId: "file-1", fromLine: 1_500)
    }
    let first = try await engine.next(.fileRead)
    engine.type()
    first.answer.resume(throwing: ClientFailure.timeout)
    try await engine.answerWrite()
    try await engine.answerRead(from: 1_500, revision: "4")
    try await load.value
    #expect(engine.shownFrom == 1_500)
  }

  /// Save, format, revert and the review buttons read the loaded page this way.
  @MainActor @Test func aReloadAskedForIsNotShownOverAKeyTypedMeanwhile() async throws {
    let engine = HeldEngine()
    let reload = Task { try await engine.client.reloadEditorFile("file-1") }
    let first = try await engine.next(.fileRead)
    engine.type()
    try engine.answer(first, from: 0, total: 10_000)
    try await reload.value
    #expect(engine.lines == 20_000)
    try await engine.answerWrite()
    // The reload that was not shown is asked again.
    try await engine.answerRead(from: 0, total: 10_000, revision: "4")
    try await until { engine.lines == 10_000 }
  }

  /// A writer that stopped with edits still held must not leave a command waiting in silence.
  @MainActor @Test func goToLineSaysWhyWhenEditsAreHeldAndNothingSendsThem() async throws {
    let engine = HeldEngine()
    engine.client.editorWriteQueues["file-1"] = [[engine.edit]]
    await #expect(throws: ClientFailure.self) {
      try await engine.client.goToEditorLine("file-1", line: 19_998)
    }
    #expect(engine.client.editorNavigationTarget == nil)
    #expect(engine.reads == 0)
  }

  @MainActor @Test func aLineWhosePageCannotBeReadLeavesNoTargetBehind() async throws {
    let engine = HeldEngine()
    let goTo = Task { try await engine.client.goToEditorLine("file-1", line: 4_999) }
    try await engine.next(.fileRead).answer.resume(throwing: ClientFailure.timeout)
    await #expect(throws: ClientFailure.self) { try await goTo.value }
    // Left pending, it would move the caret when its line came into view later.
    #expect(engine.client.editorNavigationTarget == nil)
  }

  @MainActor @Test func aFileThatShrankWhileItsPageWasReadIsLandedOnItsLastLine() async throws {
    let engine = HeldEngine()
    let goTo = Task { try await engine.client.goToEditorLine("file-1", line: 19_998) }
    let first = try await engine.next(.fileRead)
    try engine.answer(first, from: 5_000, total: 5_000, asked: 19_498)
    try await engine.answerRead(from: 4_999, total: 5_000)
    try await goTo.value
    let page = try #require(engine.client.editorFiles["file-1"]?.viewport)
    let target = try #require(engine.client.editorNavigationTarget)
    #expect(page.fromLine == 4_999)
    #expect(EditorViewportPaging.landing(target, in: page) != nil)
  }
#endif
