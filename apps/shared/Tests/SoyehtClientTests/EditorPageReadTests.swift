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

    init() {
      client.connected = true
      client.connectionActor = Actor(role: .human_local, client: "test")
      client.requestStub = { [weak self] method, params in
        try await withCheckedThrowingContinuation { answer in
          self?.calls.append(Call(method: method, params: params, answer: answer))
        }
      }
      client.acceptEditorRead(largeFilePage(total: 20_000, from: 0))
    }

    var shownFrom: UInt32? { client.editorFiles["file-1"]?.viewport?.fromLine }

    /// The oldest waiting request of `method`, once one waits.
    func next(_ method: RequestMethod) async throws -> Call {
      try await until { self.calls.contains { $0.method == method } }
      let index = try #require(calls.firstIndex { $0.method == method })
      return calls.remove(at: index)
    }

    /// Answers the next read, which must be of the page from `from`.
    func answerRead(from: UInt32, total: UInt32 = 20_000) async throws {
      try answer(try await next(.fileRead), from: from, total: total)
    }

    /// `asked` is the line the read named, when the file is by now too short for it.
    func answer(_ read: Call, from: UInt32, total: UInt32 = 20_000, asked: UInt32? = nil) throws {
      #expect(read.params["fromLine"].int == Int(asked ?? from))
      read.answer.resume(returning: try .encoded(largeFilePage(total: total, from: from)))
    }

    func answerWrite() async throws {
      var file = largeFilePage(total: 20_000, from: 0).file
      file.revision = "4"
      try await next(.fileWrite).answer.resume(
        returning: try .encoded(FileWriteResult(file: file, changedLines: [0])))
    }

    func type() {
      let caret = TextPosition(line: 0, column: 0)
      client.enqueueEditorEdits(
        fileId: "file-1",
        edits: [TextEdit(range: SoyehtProtocol.TextRange(start: caret, end: caret), text: "x")])
    }
  }

  /// Lets what was just answered run to wherever it waits next.
  private func letAnswersRun() async {
    for _ in 0..<100 { await Task.yield() }
  }

  @MainActor @Test func aReloadAnsweredAfterGoToLineDoesNotBringTheOldPageBack() async throws {
    let engine = HeldEngine()
    engine.client.scheduleEditorRefresh("file-1")
    let reload = try #require(engine.client.editorRefreshTasks["file-1"])
    let old = try await engine.next(.fileRead)
    let goTo = Task { try await engine.client.goToEditorLine("file-1", line: 19_998) }
    try await engine.answerRead(from: 19_498)
    try await goTo.value
    try engine.answer(old, from: 0)
    await reload.value
    #expect(engine.shownFrom == 19_498)
  }

  /// A change reported while the page is read asks for the old page again.
  @MainActor @Test func aReloadAskedWhileGoToLineReadsDoesNotReplaceItsPage() async throws {
    let engine = HeldEngine()
    let goTo = Task { try await engine.client.goToEditorLine("file-1", line: 19_998) }
    let first = try await engine.next(.fileRead)
    engine.client.scheduleEditorRefresh("file-1")
    let reload = try #require(engine.client.editorRefreshTasks["file-1"])
    let old = try await engine.next(.fileRead)
    try engine.answer(first, from: 19_498)
    let again = try await engine.next(.fileRead)
    try engine.answer(old, from: 0)
    try engine.answer(again, from: 19_498)
    try await goTo.value
    await reload.value
    #expect(engine.shownFrom == 19_498)
  }

  @MainActor @Test func aKeyTypedWhileTheNextPageIsReadIsNotTakenOffTheScreen() async throws {
    let engine = HeldEngine()
    let load = Task {
      try await engine.client.loadEditorViewport(fileId: "file-1", fromLine: 1_500)
    }
    let first = try await engine.next(.fileRead)
    engine.type()
    try engine.answer(first, from: 1_500)
    await letAnswersRun()
    // The answer does not hold the key, so the page on screen stays.
    #expect(engine.shownFrom == 0)
    try await engine.answerWrite()
    try await engine.answerRead(from: 1_500)
    try await load.value
    #expect(engine.shownFrom == 1_500)
  }

  @MainActor @Test func aPageRefusedBecauseTheFileMovedOnIsAskedAgain() async throws {
    let engine = HeldEngine()
    let load = Task {
      try await engine.client.loadEditorViewport(fileId: "file-1", fromLine: 1_500)
    }
    let first = try await engine.next(.fileRead)
    engine.type()
    first.answer.resume(throwing: ClientFailure.timeout)
    try await engine.answerWrite()
    let again = try await engine.next(.fileRead)
    #expect(again.params["revision"].string == "4")
    try engine.answer(again, from: 1_500)
    try await load.value
    #expect(engine.shownFrom == 1_500)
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
