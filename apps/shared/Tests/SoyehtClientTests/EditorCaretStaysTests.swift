#if os(macOS)
  import Foundation
  import SoyehtProtocol
  import Testing

  @testable import SoyehtClient

  private let lastOfFourteen = numberedLines(14) + "\n"

  @MainActor @Test func theReloadAfterReturnAtTheEndHoldsTheNewLine() async throws {
    let engine = try TextEngine(lastOfFourteen)
    let end = TextPosition(line: 14, column: 0)
    engine.client.enqueueEditorEdits(
      fileId: "file-1",
      edits: [TextEdit(range: SoyehtProtocol.TextRange(start: end, end: end), text: "\n")])
    try await until { engine.isSettled }
    let reloaded = try #require(engine.view?.viewport)
    #expect(reloaded.file.lineCount == 16)
    #expect(reloaded.toLine == 16)
    #expect(
      EditorViewportPaging.localOffset(TextPosition(line: 15, column: 0), in: reloaded) != nil)
    // The view, at line 7 of the file, is not sent to a page that starts there.
    #expect(
      EditorViewportPaging.requestedStart(
        visibleFrom: 6, visibleLines: 12, loadedFrom: reloaded.fromLine, loadedTo: reloaded.toLine,
        totalLines: reloaded.file.lineCount, askedLines: engine.view?.viewportRequestedLines) == nil
    )
  }

  /// The tester's case: Command-Down, Return, AAA, with the view scrolled down to line 7.
  @MainActor @Test(arguments: [14, 15], [true, false])
  func returnAtTheEndThenTypingWritesOnTheNewLine(count: Int, wraps: Bool) async throws {
    for text in [numberedLines(count), numberedLines(count) + "\n"] {
      let surface = try await CaretSurface(text, wraps: wraps)
      surface.scroll(to: 6)
      let last = surface.engine.lines.count - 1
      try surface.click(line: last)
      surface.type("\n")
      try await surface.settle(revision: 2)
      #expect(surface.position == [UInt32(last) + 1, 0])
      surface.type("AAA")
      try await surface.settle(revision: 5)
      #expect(surface.engine.text == text + "\nAAA")
      #expect(surface.position == [UInt32(last) + 1, 3])
    }
  }

  /// The rule: what is typed after an edit goes where that edit put the caret.
  @MainActor @Test(arguments: ["\n", "x"], [true, false])
  func whatIsTypedNextGoesWhereTheLastKeyPutTheCaret(key: String, wraps: Bool) async throws {
    let lines = lastOfFourteen.components(separatedBy: "\n")
    for (line, column) in [
      (0, 0), (0, 3), (0, 6), (6, 0), (6, 3), (6, 6), (13, 0), (13, 7), (14, 0),
    ] {
      let surface = try await CaretSurface(lastOfFourteen, wraps: wraps)
      surface.scroll(to: 6)
      try surface.click(line: line, column: column)
      surface.type(key)
      try await surface.settle(revision: 2)
      surface.type("AAA")
      try await surface.settle(revision: 5)
      var expected = lines
      expected[line] = lines[line].prefix(column) + key + "AAA" + lines[line].dropFirst(column)
      #expect(
        surface.engine.lines == expected.joined(separator: "\n").components(separatedBy: "\n"))
      #expect(surface.text == surface.engine.text)
      let after =
        key == "\n"
        ? [UInt32(line) + 1, 3] : [UInt32(line), UInt32(column) + 4]
      #expect(surface.position == after)
    }
  }

  /// `:%s` right after a Return at the end: the page read after it holds the new line too.
  @MainActor @Test func aSubstitutionLeavesTheCaretOnTheNewLine() async throws {
    let surface = try await CaretSurface(lastOfFourteen)
    try surface.click(line: 14)
    surface.type("\n")
    _ = try await surface.engine.client.substituteEditorFile(
      fileId: "file-1", pattern: "line", replacement: "row", everyMatch: true)
    try await surface.settle(revision: 3)
    #expect(surface.text == lastOfFourteen.replacingOccurrences(of: "line", with: "row") + "\n")
    #expect(surface.position == [15, 0])
    surface.type("z")
    try await surface.settle(revision: 4)
    #expect(surface.engine.lines.last == "z")
  }

  @MainActor @Test func severalLinesPastedAtTheEndKeepTheCaretAfterThem() async throws {
    let surface = try await CaretSurface(lastOfFourteen)
    try surface.click(line: 14)
    surface.paste("one\ntwo\nthree\n")
    try await surface.settle(revision: 2)
    surface.type("AAA")
    try await surface.settle(revision: 5)
    #expect(surface.engine.text == lastOfFourteen + "one\ntwo\nthree\nAAA")
    #expect(surface.position == [17, 3])
  }

  @MainActor @Test func deletingTheLastLineKeepsTheCaretAtTheNewEnd() async throws {
    let surface = try await CaretSurface(lastOfFourteen)
    try surface.click(line: 14)
    surface.backspace()
    try await surface.settle(revision: 2)
    #expect(surface.position == [13, 7])
    surface.type("AAA")
    try await surface.settle(revision: 5)
    #expect(surface.engine.text == numberedLines(14) + "AAA")
  }

  /// Return on the last line of a full page pushes the caret's line past what a page can hold.
  @MainActor @Test(arguments: [2_000, 5_000], [true, false])
  func aLineAddedPastTheEndOfAFullPageKeepsTheCaret(total: Int, settles: Bool) async throws {
    let surface = try await CaretSurface(numberedLines(total))
    let last = Int(try #require(surface.engine.view?.viewport).toLine) - 1
    try surface.click(line: last)
    surface.type("\n\n")
    if settles { try await surface.settle(revision: 3) }
    surface.type("AAA")
    try await surface.settle(revision: 6)
    #expect(surface.engine.lines.count == total + 2)
    #expect(surface.engine.lines[last...].prefix(3) == ["line \(last + 1)", "", "AAA"])
    #expect(surface.position == [UInt32(last) + 2, 3])
  }

  @MainActor @Test func returnAtTheEndOfALongFileKeepsTheCaret() async throws {
    let surface = try await CaretSurface(numberedLines(5_000))
    surface.scroll(to: 4_980)
    try await surface.settle()
    try surface.click(line: 4_999)
    surface.type("\n")
    try await surface.settle(revision: 2)
    surface.type("AAA")
    try await surface.settle(revision: 5)
    #expect(surface.engine.text == numberedLines(5_000) + "\nAAA")
    #expect(surface.position == [5_000, 3])
  }

  // MARK: The caret is on no page the view has

  @MainActor @Test(arguments: [true, false])
  func aKeyTypedAfterScrollingFarAwayGoesToTheCaret(wraps: Bool) async throws {
    let surface = try await CaretSurface(numberedLines(9_000), wraps: wraps)
    try surface.click(line: 3, column: 4)
    surface.scroll(to: 6_000)
    try await surface.settle()
    #expect(surface.position == [3, 4])
    surface.type("AA\nB")
    // Nothing was typed at the place the text view fell back to.
    #expect(surface.engine.client.editorWriteTasks.isEmpty)
    try await surface.settle(revision: 5)
    var expected = numberedLines(9_000).components(separatedBy: "\n")
    expected.replaceSubrange(3...3, with: ["lineAA", "B 4"])
    #expect(surface.engine.lines == expected)
    #expect(surface.position == [4, 1])
  }

  @MainActor @Test func scrollingBackFindsTheCaretAndAClickElsewhereReplacesIt() async throws {
    let surface = try await CaretSurface(numberedLines(9_000))
    try surface.click(line: 3, column: 4)
    for line: UInt32 in [6_000, 0] {
      surface.scroll(to: line)
      try await surface.settle()
      #expect(surface.position == [3, 4])
      #expect((surface.caret.away == nil) == (line == 0))
    }
    surface.scroll(to: 6_000)
    try await surface.settle()
    try surface.click(line: 6_001, column: 0)
    surface.type("X")
    try await surface.settle(revision: 2)
    #expect(surface.engine.lines[6_001] == "Xline 6002")
  }

  /// The write is answered, and its reload made, after the view has moved to another page.
  @MainActor @Test func anEditAnsweredAfterTheViewScrolledKeepsTheCaret() async throws {
    let surface = try await CaretSurface(numberedLines(9_000))
    try surface.click(line: 3)
    surface.type("\n")
    surface.scroll(to: 6_000)
    try await surface.settle(revision: 2)
    #expect(surface.position == [4, 0])
    surface.type("A")
    try await surface.settle(revision: 3)
    #expect(surface.engine.lines[4] == "A")
  }

  /// A view of 9,000 lines whose caret is on line 3, scrolled to line 6,000.
  @MainActor private func scrolledAway() async throws -> CaretSurface {
    let surface = try await CaretSurface(numberedLines(9_000))
    try surface.click(line: 3, column: 0)
    surface.scroll(to: 6_000)
    try await surface.settle()
    return surface
  }

  /// A read that waits until the test answers it.
  @MainActor final class HeldRead {
    private var answer: CheckedContinuation<Void, any Error>?
    var isAsked: Bool { answer != nil }
    func hold() async throws { try await withCheckedThrowingContinuation { answer = $0 } }
    func resume(failing error: (any Error)? = nil) {
      if let error { answer?.resume(throwing: error) } else { answer?.resume() }
      answer = nil
    }
  }

  /// That view after the key "A", while the page of its caret is read, which waits for the test.
  /// The reads after it are answered at once.
  @MainActor private func aKeyWaiting() async throws -> (view: CaretSurface, read: HeldRead) {
    let surface = try await scrolledAway()
    let read = HeldRead()
    surface.engine.beforeRead = { _ in try await read.hold() }
    surface.type("A")
    try await until { read.isAsked }
    surface.engine.beforeRead = nil
    return (surface, read)
  }

  /// An edit on the page on screen, far from the caret, that waits for the choice of a conflict.
  @MainActor private func holdAnEdit(on surface: CaretSurface) {
    // Without the conflict the first page read would send the edit.
    surface.engine.conflicted = true
    let place = TextPosition(line: 6_001, column: 0)
    var queue = EditorWriteQueue(base: "1", seenDiskRevision: "1")
    queue.append(
      [TextEdit(range: TextRange(start: place, end: place), text: "held")], base: "1",
      seenDiskRevision: "1")
    queue.halt = .conflict
    surface.engine.client.editorWriteQueues["file-1"] = queue
  }

  /// A key asks for the caret's page, and the connection ends while that is read.
  @MainActor private func loseTheConnectionInTheRead(of surface: CaretSurface) async throws {
    let client = surface.engine.client
    surface.engine.beforeRead = { _ in client.disconnect() }
    surface.type("A")
    try await until { !client.connected }
    await letRun()
  }

  @MainActor private func letRun() async { for _ in 0..<200 { await Task.yield() } }

  /// Another writer adds lines above the caret while an edit is on its way, such as a drop: before
  /// the caret's page is asked for, or while it is read, also so many that the line is past that
  /// page, which starts 500 lines above it.
  @MainActor @Test(arguments: [(false, 2), (true, 2), (true, 1_600)])
  func keysThatWaitGoWithTheirLine(reading: Bool, added: Int) async throws {
    let surface = try await CaretSurface(numberedLines(9_000))
    let engine = surface.engine
    surface.scroll(to: 4_990)
    try await surface.settle()
    try surface.click(line: 5_000, column: 0)
    surface.scroll(to: 3)
    try await surface.settle()
    #expect(surface.caret.away?.line == 5_000)
    let read = HeldRead()
    engine.beforeRead = { if $0.fromLine > 2_000 { try await read.hold() } }
    if reading {
      surface.type("A")
      try await until { read.isAsked }
    }
    var lines = engine.lines
    lines.insert(contentsOf: (0..<added).map { "added \($0)" }, at: 10)
    engine.change(to: lines.joined(separator: "\n"))
    let drop = TextPosition(line: 50, column: 0)
    engine.client.enqueueEditorEdits(
      fileId: "file-1", edits: [TextEdit(range: TextRange(start: drop, end: drop), text: "drop ")])
    if !reading { surface.type("A") }
    // The view draws nothing meanwhile.
    try await until {
      read.isAsked && engine.revision == 3 && engine.client.editorWriteTasks["file-1"] == nil
    }
    engine.beforeRead = nil
    read.resume()
    try await surface.settle(revision: 4)
    lines[50 + added] = "drop line 51"
    lines[5_000 + added] = "Aline 5001"
    #expect(engine.lines == lines)
    #expect(surface.position == [UInt32(5_000 + added), 1])
    #expect(engine.client.problem == nil)
  }

  /// Go to Line while a key waits: the key has no place any more, and the person is told. The page
  /// of line 200 holds the caret's line too, so that one is back for a moment.
  @MainActor @Test(arguments: [6_005, 200] as [UInt32])
  func aJumpWhileKeysWaitSaysThatTheyWereNotTyped(line: UInt32) async throws {
    let (surface, read) = try await aKeyWaiting()
    let client = surface.engine.client
    try await client.goToEditorLine("file-1", line: line)
    surface.draw()
    #expect(surface.position == [line, 0])
    try await until { client.problem != nil }
    #expect(client.problem == ClientPolicy.editorKeysNotTyped)
    read.resume()
    try await surface.settle()
    #expect(surface.position == [line, 0])
    #expect(surface.engine.revision == 1)
  }

  /// The keys that waited were typed for the old place, not for the one just clicked.
  @MainActor @Test func aCaretPutElsewhereDropsTheKeysThatWaited() async throws {
    let (surface, read) = try await aKeyWaiting()
    try surface.click(line: 6_001, column: 0)
    surface.type("X")
    read.resume()
    try await surface.settle(revision: 2)
    #expect(surface.engine.lines[3] == "line 4")
    #expect(surface.engine.lines[6_001] == "Xline 6002")
    // The jump to the first place does not take the caret from the second.
    #expect(surface.position == [6_001, 1])
    #expect(surface.engine.client.problem == ClientPolicy.editorKeysNotTyped)
  }

  /// Another command's page came instead of the caret's: the keys have no place, and are not left
  /// waiting for the next one.
  @MainActor @Test func keysWhosePageLostToAnotherCommandAreDroppedAndToldOnce() async throws {
    let surface = try await scrolledAway()
    let client = surface.engine.client
    surface.engine.beforeRead = { [engine = surface.engine] _ in
      engine.beforeRead = nil
      try await client.reloadEditorPage("file-1", showing: 8_500)
    }
    surface.type("AB")
    try await until { client.problem != nil }
    #expect(client.problem == ClientPolicy.editorKeysNotTyped)
    #expect(surface.engine.revision == 1)
    surface.type("C")
    try await surface.settle(revision: 2)
    #expect(surface.engine.lines[3] == "Cline 4")
  }

  /// The caret's page came, and another replaced it before the view drew it.
  @MainActor @Test func keysWhosePageWasReplacedBeforeItWasDrawnAreToldToo() async throws {
    let surface = try await scrolledAway()
    let client = surface.engine.client
    surface.type("A")
    try await until { surface.engine.view?.viewport?.fromLine == 0 }
    await letRun()
    client.acceptEditorRead(try surface.engine.page(from: 5_000), requested: 2_000)
    surface.look += 1
    surface.draw()
    // Not while the view is drawn, whose update must not change what it observes.
    #expect(client.problem == nil)
    try await until { client.problem != nil }
    #expect(client.problem == ClientPolicy.editorKeysNotTyped)
    #expect(surface.engine.revision == 1)
  }

  @MainActor @Test func aPageThatCannotBeReadIsToldOnceAndNotForEveryKey() async throws {
    let surface = try await scrolledAway()
    let client = surface.engine.client
    surface.engine.beforeRead = { _ in throw ClientFailure.timeout }
    surface.type("A")
    try await until { client.problem != nil }
    client.problem = nil
    let reads = surface.engine.reads
    surface.type("B")
    try await until { surface.engine.reads > reads }
    await letRun()
    #expect(client.problem == nil)
    // Back at the caret, a later failure is a new one.
    surface.engine.beforeRead = nil
    surface.type("C")
    try await surface.settle(revision: 2)
    #expect(surface.engine.lines[3] == "Cline 4")
    surface.scroll(to: 6_000)
    try await surface.settle()
    surface.engine.beforeRead = { _ in throw ClientFailure.timeout }
    surface.type("D")
    try await until { client.problem != nil }
  }

  /// The page of the caret has no room for an edit that waits for a choice, and has none for the
  /// next key either.
  @MainActor @Test func heldEditsAreNotSentAgainForEveryKeyThatHasNoPage() async throws {
    let surface = try await scrolledAway()
    let client = surface.engine.client
    holdAnEdit(on: surface)
    surface.type("A")
    try await until { client.problem != nil }
    #expect(client.problem == ClientPolicy.editorKeysNotTyped)
    client.problem = nil
    let reads = surface.engine.reads
    surface.type("BC")
    await letRun()
    #expect(surface.engine.reads == reads)
    #expect(surface.engine.revision == 1)
    #expect(client.problem == nil)
    // Once they are gone from here, a key asks for its page again.
    client.editorWriteQueues["file-1"] = nil
    surface.type("D")
    try await surface.settle(revision: 2)
    #expect(surface.engine.lines[3] == "Dline 4")
  }

  @MainActor @Test func aConnectionThatEndsWhileThePageIsReadIsTold() async throws {
    let surface = try await scrolledAway()
    let client = surface.engine.client
    try await loseTheConnectionInTheRead(of: surface)
    #expect(client.problem == ClientPolicy.editorKeysNotTyped)
    #expect(client.editorWriteQueues.isEmpty)
    #expect(surface.engine.revision == 1)
  }

  /// The first keys are lost with the connection. The next one finds the conflict still there, so
  /// the edit stays held, the caret's page has no room, and the keys typed then are told too.
  @MainActor @Test func keysLostAfterTheConnectionIsBackAreTold() async throws {
    let surface = try await scrolledAway()
    let client = surface.engine.client
    holdAnEdit(on: surface)
    try await loseTheConnectionInTheRead(of: surface)
    #expect(client.problem == ClientPolicy.editorKeysNotTyped)
    client.problem = nil

    surface.engine.beforeRead = nil
    try await surface.engine.connect()
    await client.settleEditorWrites("file-1")
    #expect(client.editorWriteQueues["file-1"]?.halt == .conflict)
    #expect(client.problem == nil)
    surface.type("B")
    try await until { client.problem != nil }
    #expect(client.problem == ClientPolicy.editorKeysNotTyped)
  }

  /// The answer for the file the pane showed before says nothing of the keys typed in this one.
  @MainActor @Test func aPageThatFailsForTheLastFileLeavesTheKeysOfThisOne() async throws {
    let surface = try await scrolledAway()
    let (engine, keeper) = (surface.engine, surface.caret)
    let (first, second) = (HeldRead(), HeldRead())
    engine.beforeRead = { try await ($0.fileId == "file-1" ? first : second).hold() }
    surface.type("A")
    try await until { first.isAsked }
    var page = largeFilePage(total: 9_000, from: 5_000)
    page.file.fileId = "file-2"
    engine.client.acceptEditorRead(page)
    keeper.follow("file-2", in: engine.client)
    // The key of the file that left the pane was not typed.
    try await until { engine.client.problem != nil }
    engine.client.problem = nil
    let caretIsAway = { page in
      _ = keeper.selections(
        in: page, previous: [NSRange(location: 0, length: 0)], text: "line 3", from: 3)
    }
    caretIsAway(page)
    var done = 0
    let waits = keeper.holds { done += 1 }
    #expect(waits)
    try await until { second.isAsked }
    first.resume(failing: ClientFailure.timeout)
    await letRun()
    #expect(engine.client.problem == nil)
    caretIsAway(largeFilePage(total: 9_000, from: 0))
    try await until { done == 1 }
    second.resume()
  }

  @MainActor @Test func aKeyThatDoesNotFitAmongThoseThatWaitIsTold() async throws {
    let surface = try await scrolledAway()
    let read = HeldRead()
    surface.engine.beforeRead = { _ in try await read.hold() }
    var done = 0
    for _ in 0..<EditorCaretKeeper.keyLimit { _ = surface.caret.holds { done += 1 } }
    #expect(surface.engine.client.problem == nil)
    _ = surface.caret.holds { done += 1 }
    try await until { surface.engine.client.problem != nil }
    #expect(surface.engine.client.problem == ClientPolicy.editorKeysNotTyped)
    try await until { read.isAsked }
    surface.engine.beforeRead = nil
    read.resume()
    try await until {
      surface.draw()
      return done == EditorCaretKeeper.keyLimit
    }
  }

  /// The click comes before what the last key started has run. The caret stays where the click
  /// put it, and the message still owed for the keys is not taken for one about later keys.
  @MainActor @Test func aClickRightAfterALostKeyDoesNotSilenceTheNextOne() async throws {
    let surface = try await scrolledAway()
    let client = surface.engine.client
    for _ in 0...EditorCaretKeeper.keyLimit { _ = surface.caret.holds {} }
    try surface.click(line: 6_001, column: 0)
    try await until { client.problem != nil }
    client.problem = nil

    surface.scroll(to: 3)
    try await surface.settle()
    #expect(surface.caret.away?.line == 6_001)
    surface.engine.beforeRead = { _ in throw ClientFailure.timeout }
    surface.type("B")
    try await until { client.problem != nil }
    #expect(client.problem == ClientPolicy.editorKeysNotTyped)
    #expect(surface.engine.revision == 1)
  }

  /// Shift+Command+Down selects from the caret, which the text view shows elsewhere.
  @MainActor @Test func aSelectionToTheEndStartsAtACaretThatIsOffScreen() async throws {
    let surface = try await CaretSurface(numberedLines(5_000))
    surface.scroll(to: 3_190)
    try await surface.settle()
    try surface.click(line: 3_200, column: 2)
    surface.scroll(to: 3)
    try await surface.settle()
    #expect(surface.caret.away?.line == 3_200)
    surface.selectToEnd()
    // The end of the file comes on screen first, and then the selection up to it.
    try await until {
      surface.draw()
      return surface.selection.last == [4_999, 9] && surface.selection.first != [4_999, 9]
    }
    #expect(surface.selection == [[3_200, 2], [4_999, 9]])
  }

  @Test func onlyCommandsThatStartFromTheCaretWaitForIt() {
    for command in [
      "moveUp:", "deleteBackward:", "insertNewline:", "moveToEndOfLine:",
      "moveToBeginningOfDocumentAndModifySelection:", "moveToEndOfDocumentAndModifySelection:",
    ] {
      #expect(EditorCaretKeeper.startsFromCaret(command))
    }
    for command in ["scrollPageDown:", "moveToEndOfDocument:", "cancelOperation:"] {
      #expect(!EditorCaretKeeper.startsFromCaret(command))
    }
  }

  // MARK: Without a connection

  @MainActor @Test func aLostConnectionKeepsTheTextAndTheCaretAndSendsThemLater() async throws {
    let surface = try await CaretSurface(lastOfFourteen)
    try surface.click(line: 14)
    surface.engine.client.disconnect()
    for key in ["\n", "A", "\n", "B"] {
      surface.type(key)
      surface.look += 1
      surface.draw()
    }
    #expect(surface.text == lastOfFourteen + "\nA\nB")
    #expect(surface.position == [16, 1])
    #expect(surface.engine.revision == 1)
    try await surface.engine.connect()
    try await until { surface.engine.isSettled }
    surface.draw()
    surface.type("C")
    try await until { surface.engine.isSettled && surface.engine.text.hasSuffix("C") }
    #expect(surface.engine.text == lastOfFourteen + "\nA\nBC")
    #expect(surface.engine.client.problem == nil)
  }

  @MainActor @Test func theNoticeSaysWhetherAKeyHasAPlace() async throws {
    let engine = try TextEngine(numberedLines(9_000))
    let view = try #require(engine.view)
    let (held, away) = (TextPosition(line: 3, column: 0), TextPosition(line: 6_000, column: 0))
    #expect(engine.client.editorConnectionNotice(view, caret: held) == nil)
    #expect(engine.client.editorConnectionNotice(view, caret: away) == nil)
    engine.client.disconnect()
    #expect(
      engine.client.editorConnectionNotice(view, caret: held) == ClientPolicy.editorNotConnected)
    #expect(
      engine.client.editorConnectionNotice(view, caret: away)
        == ClientPolicy.editorNotConnectedCaretAway)
  }

  @MainActor @Test func aKeyWithNoPlaceIsNotTakenAndAClickGivesItOne() async throws {
    let surface = try await scrolledAway()
    let client = surface.engine.client
    let notice = {
      surface.engine.view.flatMap {
        client.editorConnectionNotice(
          $0, caret: surface.position.map { TextPosition(line: $0[0], column: $0[1]) })
      }
    }
    client.disconnect()
    let (text, reads) = (surface.text, surface.engine.reads)
    surface.type("A")
    await letRun()
    surface.draw()
    #expect(surface.text == text)
    #expect(surface.position == [3, 0])
    #expect(client.editorWriteQueues.isEmpty)
    #expect(surface.engine.reads == reads)
    #expect(client.problem == nil)
    #expect(notice() == ClientPolicy.editorNotConnectedCaretAway)

    try surface.click(line: 6_001, column: 0)
    #expect(notice() == ClientPolicy.editorNotConnected)
    surface.type("X")
    surface.draw()
    #expect(surface.position == [6_001, 1])
    try await surface.engine.connect()
    try await until { surface.engine.isSettled }
    #expect(surface.engine.lines[6_001] == "Xline 6002")
    #expect(surface.engine.lines[3] == "line 4")
  }

  @MainActor @Test func anArrowWithoutAConnectionMovesOnThePageAndAsksForNone() async throws {
    let surface = try await scrolledAway()
    surface.engine.client.disconnect()
    let reads = surface.engine.reads
    surface.moveDown()
    surface.moveDown()
    await letRun()
    #expect(surface.engine.reads == reads)
    #expect(surface.caret.away == nil)
    let page = try #require(surface.engine.view?.viewport)
    let line = try #require(surface.position?.first)
    #expect(line > page.fromLine && line < page.toLine)
  }

  // MARK: The page and the text on screen

  /// Between a key and its reload the client still holds the page without it, and a change of the
  /// theme or of the diagnostics draws again.
  @MainActor @Test func thePageReadBeforeAKeyIsNotDrawnOverIt() async throws {
    let surface = try await CaretSurface(numberedLines(14))
    try surface.click(line: 13)
    surface.type("\n")
    surface.look = 1
    surface.draw()
    #expect(surface.text == numberedLines(14) + "\n")
    try await surface.settle(revision: 2)
    #expect(surface.drawnLook == 1)
    #expect(surface.text == numberedLines(14) + "\n")
  }

  /// A read with no place for the key on its way is not taken, and the page held is as old as it
  /// was.
  @MainActor @Test func aPageThatIsNotTakenDoesNotMakeTheHeldOneNewer() async throws {
    let surface = try await CaretSurface(numberedLines(14))
    try surface.click(line: 13)
    surface.type("\n")
    var read = try surface.engine.page(from: 0)
    read.file.revision = "9"
    let taken = surface.engine.client.acceptEditorRead(read)
    #expect(!taken)
    surface.look = 1
    surface.draw()
    #expect(surface.text == numberedLines(14) + "\n")
  }

  /// What the engine refused stays, whatever page arrives, until the person discards it; the
  /// caret is then on a line the file has.
  @MainActor @Test(arguments: [14, 2])
  func whatTheEngineRefusedStaysUntilItIsDiscarded(left count: Int) async throws {
    let surface = try await CaretSurface(numberedLines(14))
    let client = surface.engine.client
    try surface.click(line: 5, column: 0)
    surface.engine.refusal = .remote(ErrorKind.stale_version.rawValue, "File revision changed")
    surface.type("x")
    try await until { surface.engine.view?.takesEdits == false }
    surface.draw()
    let held = surface.text
    #expect(held.contains("xline 6"))
    try surface.engine.truncate(to: count)
    try await client.refreshEditorFile("file-1")
    surface.type("y")
    // The page with the refused text is no old one: a change of the theme draws it.
    surface.look = 1
    surface.draw()
    #expect(surface.drawnLook == 1)
    #expect(surface.text == held)
    #expect(surface.position == [5, 1])

    surface.engine.refusal = nil
    try await client.discardRefusedEditorEdits("file-1")
    surface.draw()
    #expect(surface.text == numberedLines(count))
    #expect(surface.position == (count == 14 ? [5, 1] : [1, 6]))
    #expect(surface.engine.view?.viewportRequestedLines == EditorViewportPaging.pageLines)
    surface.type("z")
    try await surface.settle(revision: 3)
    #expect(surface.engine.lines[count == 14 ? 5 : 1] == (count == 14 ? "lzine 6" : "line 2z"))
  }

  /// A full disk leaves the file at the revision on screen: the discard alone says that the page
  /// is another text.
  @MainActor @Test func aDiscardAfterAFullDiskPutsTheEnginesTextOnScreen() async throws {
    let surface = try await CaretSurface(numberedLines(14))
    try surface.click(line: 5, column: 0)
    surface.engine.refusal = .remote(ErrorKind.disk_full.rawValue, "The disk is full")
    surface.type("x")
    try await until { surface.engine.view?.takesEdits == false }
    surface.draw()
    #expect(surface.text.contains("xline 6"))

    surface.engine.refusal = nil
    try await surface.engine.client.discardRefusedEditorEdits("file-1")
    surface.draw()
    #expect(surface.engine.revision == 1)
    #expect(surface.text == numberedLines(14))
    surface.type("z")
    try await surface.settle(revision: 2)
    #expect(surface.engine.lines[5] == "lzine 6")
  }

  /// The page starts past the end of a file that got shorter: the engine refuses that read.
  @MainActor @Test func aFileCutShortWhileScrolledDeepIsReadAgainAtItsEnd() async throws {
    let surface = try await CaretSurface(numberedLines(9_000))
    surface.scroll(to: 6_000)
    try await surface.settle()
    try surface.click(line: 6_001, column: 0)
    try surface.engine.truncate(to: 100)
    try await surface.settle(revision: 2)
    #expect(surface.engine.client.problem == nil)
    #expect(surface.text == numberedLines(100))
    surface.type("A")
    try await surface.settle(revision: 3)
    #expect(surface.engine.text == numberedLines(100) + "A")
  }

  /// The caret is far from the text on screen, and its line goes: the end of the file is its
  /// place, not the same column of the last line.
  @MainActor @Test func aCaretWhoseLineIsGoneIsAtTheEndOfTheFile() async throws {
    let surface = try await CaretSurface(numberedLines(9_000))
    surface.scroll(to: 8_900)
    try await surface.settle()
    try surface.click(line: 8_950, column: 0)
    surface.scroll(to: 0)
    try await surface.settle()
    try surface.engine.truncate(to: 5_000)
    try await surface.settle(revision: 2)
    surface.type("A")
    try await surface.settle(revision: 3)
    #expect(surface.engine.text == numberedLines(5_000) + "A")
  }

  // MARK: The writing panes of the Mac, the iPhone and the iPad

  @MainActor @Test func aWritingPaneKeepsTheCaretOnTheLineReturnAddedAtTheEnd() async throws {
    let engine = try TextEngine(lastOfFourteen)
    var text = WritingViewportText()
    let keeper = EditorCaretKeeper()
    let view = try #require(engine.view)
    _ = text.take(view, selection: NSRange(), caret: keeper, in: engine.client)
    var caret = NSRange(location: text.source.utf16.count, length: 0)
    func type(_ keys: String) async throws {
      let made = engine.client.type(
        keys, over: caret, in: &text, caret: keeper, of: "file-1")
      let typed = NSRange(location: try #require(made).cursor, length: 0)
      try await until { engine.isSettled }
      let view = try #require(engine.view)
      let taken = text.take(view, selection: typed, caret: keeper, in: engine.client)
      caret = try #require(taken)
    }
    try await type("\n")
    #expect(place(text.position(utf16Offset: caret.location)) == [15, 0])
    try await type("AAA")
    #expect(engine.text == lastOfFourteen + "\nAAA")
  }

  /// A page is full at 2,000 lines: the line added is on none the writing pane reads.
  @MainActor @Test func aWritingPaneTypesNothingWhereTheCaretOnlyFellBackTo() throws {
    let page = largeFilePage(total: 2_001, from: 0)
    let client = EngineClient(socket: "/tmp/sn-writing-caret/engine.sock")
    client.connected = true
    client.acceptEditorRead(page)
    let file = try #require(client.editorFiles[page.file.fileId])
    var text = WritingViewportText()
    let caret = EditorCaretKeeper()
    _ = text.take(file, selection: NSRange(), caret: caret, in: client)
    let end = NSRange(location: text.source.utf16.count, length: 0)
    let made = text.replace(end, with: "\n")
    let typed = NSRange(location: try #require(made).cursor, length: 0)
    client.acceptEditorRead(page)
    let again = try #require(client.editorFiles[page.file.fileId])
    let shown = text.take(again, selection: typed, caret: caret, in: client)
    #expect(shown == nil, "the page is on screen already")
    var other = again
    other.viewport?.file.revision = "2"
    let fallback = NSRange(location: 0, length: 0)
    #expect(text.take(other, selection: typed, caret: caret, in: client) == fallback)
    #expect(place(caret.away) == [2_000, 0])

    // A key at the caret waits; none is typed at the place the text view fell back to.
    let waits = client.keeps({}, for: caret)
    #expect(waits)
    let refused = client.type("A", over: fallback, in: &text, caret: caret, of: file.file.fileId)
    #expect(refused == nil)
    let element = try #require(other.screenplayTyping(in: text, range: fallback, replacement: "A"))
    #expect(!client.type(element, in: &text, caret: caret, of: file.file.fileId))
    // A click there moves nothing, and is their choice all the same.
    caret.placed(on: 0)
    let after = client.type("A", over: fallback, in: &text, caret: caret, of: file.file.fileId)
    #expect(after?.edit.range.start.line == 0)
  }
#endif
