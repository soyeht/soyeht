#if os(macOS)
  import AppKit
  import SoyehtProtocol
  import Testing

  @testable import SoyehtClient

  // Undo and Redo of a writing pane replay the engine's history of the file. The caret lands where
  // the change was, and no key is taken until the pane shows what is left.

  extension WritingSurface {
    /// Command-Z or Shift-Command-Z, and the page it leaves drawn.
    fileprivate func replay(_ direction: EditorHistoryDirection) async throws {
      await engine.client.replayWritingHistory("file-1", direction)?.value
      try draw()
    }
  }

  @MainActor @Test(arguments: WritingSurfaceKind.allCases)
  func undoTakesBackTheLastWordTypedAndRedoBringsItBack(kind: WritingSurfaceKind) async throws {
    let pane = try WritingSurface("", kind)
    try pane.type("one two")
    try await pane.settle()
    pane.engine.history.pause()
    try pane.type(" three")
    try await pane.settle()
    let typed = pane.source

    try await pane.replay(.undo)
    #expect(pane.engine.text == String(typed.dropLast(6)))
    #expect(pane.source == pane.engine.text)
    #expect(pane.caret == [0, 7])

    try await pane.replay(.redo)
    #expect(pane.engine.text == typed)
    #expect(pane.source == typed)
    #expect(pane.caret == [0, 13])
    #expect(pane.engine.replays == [.fileUndo, .fileRedo])
    #expect(pane.engine.client.problem == nil)
  }

  @MainActor @Test func undoBringsBackADeletedParagraph() async throws {
    let document = "first\nsecond paragraph\nlast"
    let pane = try WritingSurface(document, .text)
    pane.select(NSRange(location: 6, length: 17))
    try pane.erase()
    try await pane.settle()
    #expect(pane.engine.text == "first\nlast")
    pane.select(NSRange(location: 0, length: 0))

    try await pane.replay(.undo)
    #expect(pane.source == document)
    #expect(pane.engine.text == document)
    #expect(pane.caret == [2, 0])

    try await pane.replay(.redo)
    #expect(pane.source == "first\nlast")
    #expect(pane.caret == [1, 0])
  }

  /// One step of a screenplay is what the engine's history makes it: here Return and the name
  /// typed right after it.
  @MainActor @Test func undoTakesBackAStepOfAScreenplay() async throws {
    let pane = try WritingSurface("INT. DEPOT - NIGHT", .screenplay)
    try pane.type("\nrain")
    try await pane.settle()
    let typed = pane.source
    #expect(typed != "INT. DEPOT - NIGHT")

    try await pane.replay(.undo)
    #expect(pane.source == "INT. DEPOT - NIGHT")
    #expect(pane.engine.text == "INT. DEPOT - NIGHT")
    #expect(pane.caret == [0, 18])

    try await pane.replay(.redo)
    #expect(pane.source == typed)
    #expect(pane.engine.text == typed)
  }

  @MainActor @Test(arguments: WritingSurfaceKind.allCases)
  func undoSendsWhatIsOnItsWayFirstAndHoldsTheKeys(kind: WritingSurfaceKind) async throws {
    let pane = try WritingSurface("", kind)
    try pane.type("abc")
    let undo = pane.engine.client.replayWritingHistory("file-1", .undo)
    #expect(try !pane.takes("x"), "the Undo is on its way")
    #expect(pane.engine.client.replayWritingHistory("file-1", .undo) == nil)

    await undo?.value
    #expect(pane.engine.text == "", "the three letters were in the file before the Undo")
    #expect(try !pane.takes("x"), "what the Undo left is not drawn")
    await pane.engine.client.replayWritingHistory("file-1", .undo)?.value
    #expect(try !pane.takes("x"), "an Undo with nothing left opens nothing")

    try pane.draw()
    #expect(pane.source == "")
    #expect(try pane.takes("x"))
    try await pane.settle()
    #expect(pane.engine.text == pane.source)
    #expect(pane.engine.replays == [.fileUndo, .fileUndo])
  }

  /// The engine made the change and the page that shows it cannot be read: a key would go to a
  /// place of the text that is gone. Each one is answered, as after a refused edit.
  @MainActor @Test func keysAreAnsweredWhileThePageAnUndoLeftCannotBeRead() async throws {
    let pane = try WritingSurface("", .text)
    let client = pane.engine.client
    try pane.type("abc")
    try await pane.settle()
    var fails = true
    pane.engine.beforeRead = { _ in
      if fails { throw ClientFailure.remote(ErrorKind.internal_error.rawValue, "no page") }
    }

    try await pane.replay(.undo)
    #expect(client.problem?.contains("no page") == true)
    try await until { client.editorRefreshTasks["file-1"] == nil }
    let reads = pane.engine.reads
    for key: Character in ["x", "y"] {
      client.problem = nil
      #expect(try !pane.takes(key))
      #expect(client.problem?.contains("no page") == true)
      try await until { client.editorRefreshTasks["file-1"] == nil }
    }
    #expect(pane.engine.reads >= reads + 2, "each key asks for the page again")
    // So is an Undo, which asks the engine nothing.
    client.problem = nil
    try await pane.replay(.undo)
    #expect(client.problem?.contains("no page") == true)
    #expect(pane.engine.replays == [.fileUndo])
    try await until { client.editorRefreshTasks["file-1"] == nil }
    #expect(pane.source == "abc")
    #expect(pane.engine.text == "" && !client.hasUnacknowledgedEdits("file-1"))

    fails = false
    #expect(try !pane.takes("x"))
    try await pane.settle()
    #expect(pane.source == "")
    #expect(client.problem == nil)
    try pane.type("x")
    try await pane.settle()
    #expect(pane.engine.text == "x")
  }

  @MainActor @Test(arguments: [EditorHistoryDirection.undo, .redo])
  func withNoConnectionTheTextStaysAndThePersonIsTold(
    direction: EditorHistoryDirection
  ) async throws {
    let pane = try WritingSurface("", .text)
    try pane.type("abc")
    try await pane.settle()
    pane.engine.client.disconnect()
    try pane.type("d")

    #expect(pane.engine.client.replayWritingHistory("file-1", direction) == nil)
    try pane.draw()

    #expect(pane.source == "abcd")
    #expect(pane.caret == [0, 4])
    #expect(pane.engine.text == "abc")
    #expect(pane.engine.replays.isEmpty)
    #expect(pane.engine.client.problem == ClientFailure.disconnected.localizedDescription)
    // Typing goes on as without the Undo.
    try pane.type("e")
    #expect(pane.source == "abcde")
  }

  @MainActor @Test func anUndoTheEngineRefusesLeavesTheTextAndIsTold() async throws {
    let pane = try WritingSurface("", .text)
    try pane.type("abc")
    try await pane.settle()
    pane.engine.refusal = .remote(ErrorKind.disk_full.rawValue, "The disk is full")

    try await pane.replay(.undo)

    #expect(pane.source == "abc")
    #expect(pane.caret == [0, 3])
    #expect(pane.engine.text == "abc")
    #expect(pane.engine.client.problem == "The disk is full")
    #expect(pane.engine.replays == [.fileUndo])
    pane.engine.refusal = nil
    try pane.type("d")
    try await pane.settle()
    #expect(pane.engine.text == "abcd")
  }

  /// The words before the refused one are still on screen: they are not what the person just
  /// typed, and stay. The refusal may come before the key of the Undo runs or after it.
  @MainActor @Test(arguments: [false, true])
  func anUndoAfterWhatTheEngineRefusedAsksNothing(refusedFirst: Bool) async throws {
    let pane = try await paneRefusing(.disk_full)
    var fails = true
    pane.engine.beforeRead = { _ in
      if fails { throw ClientFailure.remote(ErrorKind.internal_error.rawValue, "no page") }
    }
    if refusedFirst {
      try await until { pane.engine.client.editorWriteTasks["file-1"] == nil }
    }

    try await pane.replay(.undo)
    fails = false

    #expect(pane.engine.replays.isEmpty)
    #expect(!pane.engine.text.isEmpty)
    try await until { pane.engine.client.editorRefreshTasks["file-1"] == nil }
    _ = try pane.takes("e")
    try await pane.settle()
    #expect(pane.source == "abc")
  }

  @MainActor @Test func redoWithNothingToRedoChangesNothingAndSaysSo() async throws {
    let pane = try WritingSurface("abc", .text)
    var nothing = 0

    await pane.engine.client.replayWritingHistory("file-1", .redo) { nothing += 1 }?.value

    #expect(nothing == 1)
    #expect(pane.source == "abc")
    #expect(pane.engine.client.problem == nil)
    #expect(try pane.takes("d"))
  }

  /// A text view in a window that is never shown, with the keyboard.
  @MainActor private func focusedTextView(
    _ engine: TextEngine
  ) throws -> (WritingDocumentTextView, NSWindow) {
    let textView = WritingDocumentTextView()
    textView.documentEngine = engine.client
    textView.takeEdits(as: try #require(engine.view))
    let window = NSWindow(
      contentRect: NSRect(x: 0, y: 0, width: 400, height: 300), styleMask: [.titled],
      backing: .buffered, defer: false)
    window.isReleasedWhenClosed = false
    window.contentView?.addSubview(textView)
    #expect(window.makeFirstResponder(textView))
    return (textView, window)
  }

  @MainActor private func commandZ(shift: Bool, in window: NSWindow) throws -> NSEvent {
    try #require(
      NSEvent.keyEvent(
        with: .keyDown, location: .zero, modifierFlags: shift ? [.command, .shift] : .command,
        timestamp: 0, windowNumber: window.windowNumber, context: nil,
        characters: shift ? "Z" : "z", charactersIgnoringModifiers: shift ? "Z" : "z",
        isARepeat: false, keyCode: 6))
  }

  @MainActor @Test func theKeysAndTheMenuOfTheMacAskTheEngine() async throws {
    let engine = try TextEngine("one")
    let (textView, window) = try focusedTextView(engine)
    var zooms = 0
    textView.nothingToRedo = { zooms += 1 }
    let client = engine.client
    let type = TextPosition(line: 0, column: 3)
    client.enqueueEditorEdits(
      fileId: "file-1", edits: [TextEdit(range: .init(start: type, end: type), text: "!")])
    try await until { engine.isSettled }

    #expect(window.performKeyEquivalent(with: try commandZ(shift: false, in: window)))
    try await until { engine.text == "one" && engine.isSettled }
    #expect(window.performKeyEquivalent(with: try commandZ(shift: true, in: window)))
    try await until { engine.text == "one!" && engine.isSettled }
    #expect(zooms == 0)
    #expect(window.performKeyEquivalent(with: try commandZ(shift: true, in: window)))
    try await until { zooms == 1 }

    // The Edit menu's Undo sends `undo:`, and its Redo asks what has the keyboard (ADR 0184).
    let undo = #selector(WritingDocumentTextView.undo(_:))
    #expect(window.firstResponder?.tryToPerform(undo, with: nil) == true)
    try await until { engine.text == "one" && engine.isSettled }
    _ = NSApplication.shared
    #expect(NSApplication.redo(in: window))
    try await until { engine.text == "one!" && engine.isSettled }
    for action in [undo, #selector(WritingDocumentTextView.redo(_:))] {
      let item = NSMenuItem(title: "", action: action, keyEquivalent: "")
      #expect(textView.validateUserInterfaceItem(item))
    }
  }

  /// Neither the key nor the Edit menu asks the engine for an Undo.
  @MainActor private func expectNoUndoIsAsked(
    of engine: TextEngine, by textView: WritingDocumentTextView, in window: NSWindow,
    sourceLocation: SourceLocation = #_sourceLocation
  ) throws {
    _ = window.performKeyEquivalent(with: try commandZ(shift: false, in: window))
    textView.undo(nil)
    textView.redo(nil)
    #expect(engine.client.writingHistoryHolds.isEmpty, sourceLocation: sourceLocation)
  }

  /// Text being composed is not in the document yet: an Undo would move where it goes.
  @MainActor @Test func noUndoIsAskedWhileTextIsComposed() throws {
    let engine = try TextEngine("one")
    let (textView, window) = try focusedTextView(engine)
    textView.setMarkedText(
      "´", selectedRange: NSRange(location: 1, length: 0),
      replacementRange: NSRange(location: NSNotFound, length: 0))
    #expect(textView.hasMarkedText())

    try expectNoUndoIsAsked(of: engine, by: textView, in: window)
    #expect(textView.hasMarkedText())
  }

  /// The Edit menu and the keys reach no text behind another tab (contract 09, item 6b).
  @MainActor @Test func noUndoIsAskedForATextBehindAnotherTab() throws {
    let engine = try TextEngine("one")
    let (textView, window) = try focusedTextView(engine)
    textView.keyboard.update(textView, PaneKeyboard.State(shown: false))
    let undo = #selector(WritingDocumentTextView.undo(_:))
    let item = NSMenuItem(title: "", action: undo, keyEquivalent: "")
    #expect(!textView.validateUserInterfaceItem(item))

    try expectNoUndoIsAsked(of: engine, by: textView, in: window)
  }

  @MainActor private func screenplaySurface(
    _ text: String
  ) throws -> (WritingSurface, EngineClient, FileDocument) {
    let pane = try WritingSurface(text, .screenplay)
    let client = pane.engine.client
    let file = try #require(pane.engine.view?.file)
    client.writingDocuments["file-1"] = WritingDocumentView(
      document: WritingDocument(
        file: file, kind: .screenplay, section: .screenplays, sidecarRevision: "1",
        font: .reading_serif, focusMode: false, fullWidth: false))
    return (pane, client, file)
  }

  /// A format and a change of take name a place in the text on screen, which an Undo changes.
  @MainActor @Test func noFormatAndNoChangeOfTakeIsMadeAroundAnUndo() async throws {
    let (pane, client, _) = try screenplaySurface("abc")
    let answer = try #require(client.requestStub)
    var formats = 0
    client.requestStub = { method, params in
      guard method == .writingFormat else { return try await answer(method, params) }
      formats += 1
      guard formats > 1 else {
        return try .encoded(WritingFormatResult(file: try #require(pane.engine.view?.file)))
      }
      // An Undo comes while the format is on its way, and the engine calls the format stale.
      await client.replayWritingHistory("file-1", .undo)?.value
      throw ClientFailure.remote(ErrorKind.stale_version.rawValue, "stale")
    }
    let range = SoyehtProtocol.TextRange(
      start: TextPosition(line: 0, column: 0), end: TextPosition(line: 0, column: 1))
    func refusal(_ command: () async throws -> Void) async -> String? {
      do {
        try await command()
        return nil
      } catch { return error.localizedDescription }
    }
    func format() async -> String? {
      await refusal {
        _ = try await client.formatWritingDocument(fileId: "file-1", range: range, kind: .bold)
      }
    }
    try pane.type("d")
    try await pane.settle()

    let undo = client.replayWritingHistory("file-1", .undo)
    let select = await refusal {
      _ = try await client.selectWritingVariant(fileId: "file-1", lineId: "l", variantId: "v")
    }
    let remove = await refusal {
      _ = try await client.removeWritingVariant(fileId: "file-1", lineId: "l", variantId: "v")
    }
    for told in [await format(), select, remove] {
      #expect(told == WritingDisplayText.historyOnItsWay)
    }
    await undo?.value
    #expect(await format() == WritingDisplayText.historyOnItsWay, "not drawn yet")
    #expect(formats == 0)
    try pane.draw()
    _ = await format()
    #expect(formats == 1)

    #expect(await format() == WritingDisplayText.historyOnItsWay)
    #expect(formats == 2, "no second try on lines the Undo may have moved")
  }

  /// A page drawn while an Undo is still in flight clears the hold once the Undo finishes, so
  /// formatting is not stuck waiting for a page that is already on screen.
  @MainActor @Test func undoClearedWhenNewPageDrawsBeforeHistoryReplyResumes() async throws {
    let (pane, client, file) = try screenplaySurface("abc")
    let answer = try #require(client.requestStub)
    var formats = 0
    client.requestStub = { method, params in
      if method == .writingFormat {
        formats += 1
        return try .encoded(WritingFormatResult(file: try #require(pane.engine.view?.file)))
      }
      let result = try await answer(method, params)
      if method == .fileUndo {
        client.acceptEditorRead(try pane.engine.page(from: 0))
        try pane.draw()
      }
      return result
    }
    try pane.type("d")
    try await pane.settle()

    await client.replayWritingHistory("file-1", .undo)?.value
    #expect(pane.source == "abc")
    #expect(client.writingHistoryHolds["file-1"] == nil)
    let range = SoyehtProtocol.TextRange(
      start: TextPosition(line: 0, column: 0), end: TextPosition(line: 0, column: 1))
    _ = try await client.formatWritingDocument(fileId: "file-1", range: range, kind: .bold)
    #expect(formats == 1)

    client.discardWritingPane(file.paneId)
    #expect(!client.writingCounts.hasDrawn(.awaitsPage(0), of: "file-1"))
  }

  /// What UIKit's text view records and asks of the undo manager it is given on iPhone and iPad.
  @MainActor @Test func theUndoManagerOfAWritingTextViewRecordsNothingAndAsksTheEngine() {
    var asked: [EditorHistoryDirection] = []
    let manager = WritingHistoryUndoManager { asked.append($0) }
    final class Recorded { var undone = 0 }
    let recorded = Recorded()

    manager.registerUndo(withTarget: recorded) { $0.undone += 1 }
    #expect(manager.canUndo && manager.canRedo)
    manager.undo()
    manager.redo()

    #expect(asked == [.undo, .redo])
    #expect(recorded.undone == 0)
  }
#endif
