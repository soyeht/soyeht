#if os(macOS)
  import Foundation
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
        // Asked before a command, which is what a test waits for.
        if method == ReconnectBackoff.liveProbe.method { return .object([:]) }
        return try await withCheckedThrowingContinuation { answer in
          if method == .fileRead { self?.reads += 1 }
          self?.calls.append(Call(method: method, params: params, answer: answer))
        }
      }
      client.acceptEditorRead(largeFilePage(total: 20_000, from: 0))
    }

    var shownFrom: UInt32? { client.editorFiles["file-1"]?.viewport?.fromLine }
    var lines: UInt32? { client.editorFiles["file-1"]?.file.lineCount }
    var revision: String? { client.editorFiles["file-1"]?.file.revision }

    /// The oldest waiting request of `method`, once one waits; with `line`, the oldest that
    /// reads from there, since a reload may be waiting beside it.
    func next(_ method: RequestMethod, from line: UInt32? = nil) async throws -> Call {
      let wanted = { (call: Call) in
        call.method == method && (line == nil || call.params["fromLine"].int == line.map(Int.init))
      }
      try await until { self.calls.contains(where: wanted) }
      let index = try #require(calls.firstIndex(where: wanted))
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
      try answer(
        try await next(.fileRead, from: from), from: from, total: total, revision: revision)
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

    func find() -> Task<FileFindResult, any Error> {
      Task {
        try await client.findInEditorFile(
          "file-1",
          query: FileFindQuery(text: "line", caseSensitive: false, wholeWord: false, regex: false),
          from: TextPosition(line: 0, column: 0), direction: .next)
      }
    }

    /// Answers the engine's search: one match at the start of `line`.
    func answerFind(line: UInt32, revision: String = "3") async throws {
      let range = SoyehtProtocol.TextRange(
        start: TextPosition(line: line, column: 0), end: TextPosition(line: line, column: 4))
      try await next(.fileFind).answer.resume(
        returning: try .encoded(
          FileFindResult(
            revision: revision, total: 1, current: FileFindMatch(index: 0, range: range),
            visible: [])))
    }

    /// A scroll's page request whose read is on its way to the engine.
    func scrollInFlight(to line: UInt32) async throws -> (load: Task<Void, any Error>, read: Call) {
      let load = scroll(to: line)
      return (load, try await next(.fileRead))
    }

    /// A scroll while a command reads is dropped: it ends at once and sends nothing.
    func dropScroll(to line: UInt32, scrolledOn page: UInt64? = nil) async throws {
      let before = reads
      let dropped = scroll(to: line, scrolledOn: page)
      await settle()
      // Waiting for a read it should not have sent would hang here.
      try #require(reads == before)
      try await dropped.value
    }

    /// A Go to Line whose page read is on its way to the engine.
    func goToInFlight(_ line: UInt32) async throws -> (jump: Task<Void, any Error>, read: Call) {
      let jump = goTo(line)
      return (jump, try await next(.fileRead))
    }

    /// A find jump to `line` whose page read is on its way to the engine.
    func findInFlight(_ line: UInt32) async throws -> (
      jump: Task<FileFindResult, any Error>, read: Call
    ) {
      let jump = find()
      try await answerFind(line: line)
      return (jump, try await next(.fileRead))
    }

    /// Answers a read that a write overtook and checks that it was not taken: the screen and the
    /// newer revision stay until it is asked again. A revision gone back would have the next
    /// key's write refused and its queue dropped.
    func answerOvertaken(_ read: Call, from: UInt32) async throws {
      try answer(read, from: from)
      await settle()
      #expect(shownFrom == 0)
      #expect(revision == "4")
      try await answerRead(from: from, revision: "4")
    }

    /// What the view asks for as it scrolls.
    func scroll(to line: UInt32, scrolledOn page: UInt64? = nil) -> Task<Void, any Error> {
      Task {
        try await client.loadEditorViewport(fileId: "file-1", fromLine: line, scrolledOn: page)
      }
    }

    /// The page from line 3,000 is on screen now, and no command drew it.
    func replacePage() {
      client.acceptEditorRead(largeFilePage(total: 20_000, from: 3_000))
    }

    /// The command's only read fails, and no scroll is asked again after it.
    func failWithNothingAskedAgain(_ command: Task<Void, any Error>, _ read: Call) async {
      read.answer.resume(throwing: ClientFailure.timeout)
      await #expect(throws: ClientFailure.self) { try await command.value }
      await settle()
      #expect(reads == 1)
      #expect(shownFrom == 3_000)
    }

    func goTo(_ line: UInt32) -> Task<Void, any Error> {
      Task { try await client.goToEditorLine("file-1", line: line) }
    }

    /// The loaded text from where the pending jump puts the caret.
    func textAtTarget() throws -> String {
      let page = try #require(client.editorFiles["file-1"]?.viewport)
      let target = try #require(client.editorNavigationTarget)
      let range = try #require(EditorViewportPaging.landing(target, in: page))
      let text = page.lines.map(\.text).joined(separator: "\n") as NSString
      return text.substring(from: range.location)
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
            eventId: "1", at: "", fileId: "file-1", diskRevision: "4", changedLines: [])))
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
    let (load, first) = try await engine.scrollInFlight(to: 1_500)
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

  /// The answer is refused for what happened since it was asked, not only for what is going on
  /// when it arrives.
  @MainActor @Test func aPageAskedBeforeAKeyIsNotTakenAfterTheWriteIsAcknowledged() async throws {
    let engine = HeldEngine()
    let (load, first) = try await engine.scrollInFlight(to: 1_500)
    engine.type()
    try await engine.answerWrite()
    try await until { engine.revision == "4" }
    try await engine.answerOvertaken(first, from: 1_500)
    try await load.value
    #expect(engine.shownFrom == 1_500)
  }

  /// `:%s` writes without the key queue.
  @MainActor @Test func aPageAskedBeforeADirectWriteIsNotTaken() async throws {
    let engine = HeldEngine()
    let (load, first) = try await engine.scrollInFlight(to: 1_500)
    let origin = TextPosition(line: 0, column: 0)
    let kept = Task {
      try await engine.client.writeEditorFile(
        fileId: "file-1", baseRevision: "3",
        edits: [TextEdit(range: TextRange(start: origin, end: origin), text: "")])
    }
    try await engine.answerWrite()
    _ = try await kept.value
    try await engine.answerOvertaken(first, from: 1_500)
    try await load.value
  }

  @MainActor @Test func theLaterOfTwoScrollReadsWinsAndTheEarlierGivesUp() async throws {
    let engine = HeldEngine()
    let (earlier, first) = try await engine.scrollInFlight(to: 1_500)
    let later = engine.scroll(to: 3_000)
    let second = try await engine.next(.fileRead)
    try engine.answer(first, from: 1_500)
    await engine.settle()
    // Asked again, each would overtake the other for ever.
    #expect(engine.reads == 2)
    #expect(engine.shownFrom == 0)
    try engine.answer(second, from: 3_000)
    try await earlier.value
    try await later.value
    #expect(engine.shownFrom == 3_000)
    #expect(engine.reads == 2)
  }

  @MainActor @Test func aScrollDuringGoToLineIsDroppedAndTheLineIsReached() async throws {
    let engine = HeldEngine()
    let (goTo, read) = try await engine.goToInFlight(19_998)
    try await engine.dropScroll(to: 1_500)
    try engine.answer(read, from: 19_498)
    try await goTo.value
    #expect(try engine.textAtTarget().hasPrefix("line 19998\n"))
    // The page was drawn: the dropped request is not asked again.
    await engine.settle()
    #expect(engine.reads == 1)
    // With the jump landed, the view's own requests are served again.
    let after = engine.scroll(to: 1_500)
    try await engine.answerRead(from: 1_500)
    try await after.value
    #expect(engine.shownFrom == 1_500)
  }

  @MainActor @Test func theSecondOfTwoGoToLinesWins() async throws {
    let engine = HeldEngine()
    let (earlier, first) = try await engine.goToInFlight(19_998)
    let (later, second) = try await engine.goToInFlight(9_999)
    try engine.answer(first, from: 19_498)
    await engine.settle()
    #expect(engine.shownFrom == 0)
    try engine.answer(second, from: 9_499)
    try await earlier.value
    try await later.value
    #expect(engine.shownFrom == 9_499)
    #expect(try engine.textAtTarget().hasPrefix("line 9999\n"))
    #expect(engine.reads == 2)
  }

  /// A jump within the loaded page reads nothing, and still wins over pages on their way.
  @MainActor @Test func aJumpWithinThePageIsNotReplacedByAPageAskedBeforeIt() async throws {
    let engine = HeldEngine()
    let (scroll, first) = try await engine.scrollInFlight(to: 1_500)
    let (far, second) = try await engine.goToInFlight(19_998)
    try await engine.dropScroll(to: 3_000)
    // The jump replaces the scroll position, so the request dropped above is forgotten.
    try await engine.goTo(5).value
    try engine.answer(first, from: 1_500)
    try engine.answer(second, from: 19_498)
    try await scroll.value
    try await far.value
    await engine.settle()
    #expect(engine.shownFrom == 0)
    #expect(engine.reads == 2)
    #expect(try engine.textAtTarget().hasPrefix("line 5\n"))
  }

  /// A command that fails draws nothing, so the view would not ask again by itself.
  @MainActor @Test func aScrollDroppedForACommandThatFailsIsAskedAgain() async throws {
    let engine = HeldEngine()
    let (goTo, read) = try await engine.goToInFlight(19_998)
    try await engine.dropScroll(to: 1_500)
    read.answer.resume(throwing: ClientFailure.timeout)
    await #expect(throws: ClientFailure.self) { try await goTo.value }
    try await engine.answerRead(from: 1_500)
    try await until { engine.shownFrom == 1_500 }
  }

  /// The place was worked out on a page that had left the screen when the scroll asked.
  @MainActor @Test func aScrollOfAReplacedPageIsNotRememberedWhileACommandReads() async throws {
    let engine = HeldEngine()
    let old = try #require(engine.client.editorFiles["file-1"]?.pageRead)
    engine.replacePage()
    let (goTo, read) = try await engine.goToInFlight(19_998)
    try await engine.dropScroll(to: 1_500, scrolledOn: old)
    await engine.failWithNothingAskedAgain(goTo, read)
  }

  /// The place was good when the scroll asked, and its page was replaced while the command read,
  /// as by the page that shows what was typed without a connection.
  @MainActor @Test func aDroppedScrollIsNotAskedAgainOnAPageThatCameMeanwhile() async throws {
    let engine = HeldEngine()
    let (goTo, read) = try await engine.goToInFlight(19_998)
    try await engine.dropScroll(to: 1_500)
    engine.replacePage()
    await engine.failWithNothingAskedAgain(goTo, read)
  }

  @MainActor @Test func aScrollDuringAFindJumpIsDroppedAndTheHitIsReached() async throws {
    let engine = HeldEngine()
    let (jump, read) = try await engine.findInFlight(19_998)
    try await engine.dropScroll(to: 1_500)
    try engine.answer(read, from: 19_498)
    // The matches of the page the hit is on.
    try await engine.answerFind(line: 19_998)
    _ = try await jump.value
    #expect(engine.shownFrom == 19_498)
    #expect(try engine.textAtTarget().hasPrefix("line 19998\n"))
  }

  @MainActor @Test func aKeyTypedDuringAFindJumpStaysOnScreen() async throws {
    let engine = HeldEngine()
    let (jump, read) = try await engine.findInFlight(19_998)
    engine.type()
    try engine.answer(read, from: 19_498)
    await engine.settle()
    #expect(engine.shownFrom == 0)
    try await engine.answerWrite()
    try await engine.answerRead(from: 19_498, revision: "4")
    try await engine.answerFind(line: 19_998, revision: "4")
    _ = try await jump.value
    #expect(engine.shownFrom == 19_498)
    #expect(engine.revision == "4")
  }

  @MainActor @Test func aPageReadAcrossACloseAndReopenIsNotTaken() async throws {
    let engine = HeldEngine()
    let load = engine.scroll(to: 1_500)
    let read = try await engine.next(.fileRead)
    engine.client.discardEditorPane("pane-1")
    engine.client.acceptEditorRead(largeFilePage(total: 20_000, from: 0))
    try engine.answer(read, from: 1_500)
    try await load.value
    #expect(engine.shownFrom == 0)
  }

  @MainActor @Test func closingAFileLeavesNoCounterBehind() async throws {
    let engine = HeldEngine()
    let (load, read) = try await engine.scrollInFlight(to: 1_500)
    engine.client.invalidateEditorRefresh("file-1")
    engine.client.discardEditorPane("pane-1")
    #expect(engine.client.editorPageTurns["file-1"] == nil)
    #expect(engine.client.editorRefreshGeneration["file-1"] == nil)
    try engine.answer(read, from: 1_500)
    try await load.value
  }

  /// The scroll dropped for a command is asked in a task of its own: the file may be closed
  /// by the time that task runs, and there is then nothing to tell the person.
  @MainActor @Test func aScrollAskedAgainForAFileClosedMeanwhileSaysNothing() async throws {
    let engine = HeldEngine()
    engine.client.editorCommandReads["file-1"] = 1
    engine.client.editorDroppedScrolls["file-1"] = (line: 1_500, page: 0)
    engine.client.endEditorCommandRead("file-1", drew: false)
    engine.client.discardEditorPane("pane-1")
    await engine.settle()
    #expect(engine.reads == 0)
    #expect(engine.client.problem == nil)
  }

  /// `:%s` reads the loaded page once after its write, not once more from the write's reload.
  @MainActor @Test func aSubstitutionLeavesNoSecondReloadBehind() async throws {
    let engine = HeldEngine()
    let substituted = Task {
      try await engine.client.substituteEditorFile(
        fileId: "file-1", pattern: "line", replacement: "row", everyMatch: false)
    }
    // The page on screen is read again first, and then the text to search.
    try await engine.answerRead(from: 0)
    try await engine.answerRead(from: 0, total: 100)
    try await engine.answerWrite()
    try await engine.answerRead(from: 0, revision: "4")
    _ = try await substituted.value
    #expect(engine.client.editorRefreshTasks["file-1"] == nil)
  }

  /// Undo and Replace All read through the same path and name no target of their own here.
  @MainActor @Test func aLineWhosePageLostToALaterCommandDoesNotMoveTheCaretLater() async throws {
    let engine = HeldEngine()
    let (goTo, first) = try await engine.goToInFlight(19_998)
    let replaced = Task { try await engine.client.reloadEditorPage("file-1", showing: 3_000) }
    let second = try await engine.next(.fileRead)
    try engine.answer(first, from: 19_498)
    try await goTo.value
    #expect(engine.client.editorNavigationTarget == nil)
    try engine.answer(second, from: 2_500)
    try await replaced.value
    #expect(engine.shownFrom == 2_500)
  }

  /// Another writer moved the file on and the reload has not fired: the read must not be one the
  /// engine refuses, and the reload stays.
  @MainActor @Test func aPageReadOfAFileSomeoneElseChangedShowsTheChange() async throws {
    let engine = HeldEngine()
    try engine.changeOnDisk()
    let load = engine.scroll(to: 1_500)
    let read = try await engine.next(.fileRead, from: 1_500)
    #expect(read.params["revision"].string == nil)
    try engine.answer(read, from: 1_500, revision: "4")
    try await load.value
    #expect(engine.revision == "4")
    // The reload is still owed. On a loaded machine it has already asked for the old page, whose
    // answer is then not shown, and it asks again for the one now on screen.
    var due = try await engine.next(.fileRead)
    if due.params["fromLine"].int == 0 {
      try engine.answer(due, from: 0, revision: "4")
      due = try await engine.next(.fileRead, from: 1_500)
    }
    try engine.answer(due, from: 1_500, revision: "4")
    #expect(engine.shownFrom == 1_500)
  }

  @MainActor @Test func aRefusedPageReadLeavesTheReloadThatWasDue() async throws {
    let engine = HeldEngine()
    try engine.changeOnDisk()
    let load = engine.scroll(to: 1_500)
    try await engine.next(.fileRead, from: 1_500).answer.resume(throwing: ClientFailure.timeout)
    await #expect(throws: ClientFailure.self) { try await load.value }
    try await engine.answerRead(from: 0, revision: "4")
    try await until { engine.revision == "4" }
  }

  @MainActor @Test func aRefusedPageReadOvertakenByAKeyIsAskedAgain() async throws {
    let engine = HeldEngine()
    let (load, first) = try await engine.scrollInFlight(to: 1_500)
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

  /// The text the refused edits are in is only on the page on screen.
  @MainActor @Test func goToLineSendsWhatIsHeldAndSaysWhyWhenItIsRefused() async throws {
    let engine = HeldEngine()
    engine.client.connected = false
    engine.type()
    engine.client.connected = true
    let goTo = engine.goTo(19_998)
    try await engine.next(.fileWrite).answer.resume(
      throwing: ClientFailure.remote("disk_full", "The disk is full."))
    await #expect { try await goTo.value } throws: { saysEditsAreHeld($0) }
    #expect(engine.client.editorNavigationTarget == nil)
    // Asked again it does not send them again: the person has to say so.
    await #expect { try await engine.goTo(19_998).value } throws: { saysEditsAreHeld($0) }
    #expect(engine.shownFrom == 0)
    #expect(engine.client.editorNavigationTarget == nil)
    #expect(engine.reads == 0)
  }

  /// The page of a far line has no place for an edit that waits for a choice.
  @MainActor @Test func goToLineTurnsNoPageAwayFromEditsThatWaitForAChoice() async throws {
    let engine = FakeFileEngine(lines: (0..<5_000).map { "line \($0)" })
    try await engine.open()
    try await engine.returnToAConflict()
    await #expect { try await engine.client.goToEditorLine("file-1", line: 4_000) } throws: {
      saysEditsAreHeld($0)
    }
    #expect(engine.client.editorNavigationTarget == nil)
    #expect(engine.shown.first == "lin!?e 0")
    // A scroll stays where it is and says nothing; the conflict bar already does.
    try await engine.client.loadEditorViewport(fileId: "file-1", fromLine: 1_000)
    #expect(engine.view?.viewport?.fromLine == 0)
    // A near line's page has the edit, and is the one the jump lands in.
    try await engine.client.goToEditorLine("file-1", line: 300)
    #expect(engine.client.editorNavigationTarget?.position.line == 300)
    #expect(engine.shown.first == "lin!?e 0")
    #expect(engine.shown.count > 300)

    try await engine.keepDraft(at: "2")
    try await engine.client.goToEditorLine("file-1", line: 4_000)
    #expect(engine.shown.contains("line 4000"))
    #expect(engine.client.problem == nil)
  }

  /// The pane says that there is no connection for as long as there is none.
  @MainActor @Test func aMoveToTheEndWithoutTheEngineStaysAndRaisesNoAlert() async throws {
    let engine = HeldEngine()
    engine.client.connected = false
    engine.type()
    let page = try #require(engine.client.editorFiles["file-1"]?.viewport)
    #expect(EditorDocumentBoundary.end.move(engine.client, from: page, shift: false, {}, { nil }))
    await engine.settle()
    #expect(engine.shownFrom == 0)
    #expect(engine.client.editorNavigationTarget == nil)
    #expect(engine.client.problem == nil)
  }

  private func saysEditsAreHeld(_ error: any Error) -> Bool {
    guard case ClientFailure.editorCommand(let words) = error else { return false }
    return words == ClientPolicy.editorEditsHeld
  }

  @MainActor @Test func aLineWhosePageCannotBeReadLeavesNoTargetBehind() async throws {
    let engine = HeldEngine()
    let goTo = Task { try await engine.client.goToEditorLine("file-1", line: 4_999) }
    try await engine.next(.fileRead).answer.resume(throwing: ClientFailure.timeout)
    await #expect(throws: ClientFailure.self) { try await goTo.value }
    // Left pending, it would move the caret when its line came into view later.
    #expect(engine.client.editorNavigationTarget == nil)
    // And the command that failed no longer holds the view's requests back.
    let scroll = engine.scroll(to: 1_500)
    try await engine.answerRead(from: 1_500)
    try await scroll.value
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
