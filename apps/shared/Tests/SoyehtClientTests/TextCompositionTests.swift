#if os(macOS)
  import AppKit
  import SoyehtProtocol
  import Testing

  @testable import SoyehtClient

  // What AppKit asks of a text view for a dead key or an input method, asked by the test: no
  // window, and no input method runs.

  /// A writing pane of the Mac, without its look: the coordinator every one of them has, on a real
  /// text view. The text and the slide write a change in the same way, the screenplay in its own.
  @MainActor private final class ComposedPane: WritingTextDelegate, WritingTextCoordinator {
    let kind: WritingSurfaceKind
    let engine: TextEngine
    let textView = HostFileTextView(usingTextLayoutManager: false)
    let caret = EditorCaretKeeper()
    let undo = UndoManager()
    var text = WritingViewportText()
    private(set) var file: EditorFileView
    /// The text of each edit the engine was sent.
    private(set) var sent: [String] = []
    /// The lines the text view said its caret was on.
    private(set) var caretLines: Set<UInt32> = []
    private var drawing = false

    var client: EngineClient { engine.client }

    init(
      _ text: String, _ kind: WritingSurfaceKind = .text, opened: UInt32 = 200,
      caretAt location: Int = 0
    ) throws {
      self.kind = kind
      engine = try TextEngine(text, opened: opened)
      file = try #require(engine.view)
      super.init()
      let answer = try #require(client.requestStub)
      client.requestStub = { [weak self] method, params in
        if method == .fileWrite {
          self?.sent += try params.decoded(FileWriteParams.self).edits.map(\.text)
        }
        return try await answer(method, params)
      }
      textView.delegate = self
      textView.allowsUndo = true
      listen()
      redraw()
      textView.setSelectedRange(NSRange(location: location, length: 0))
    }

    func takePalette() {}

    func redraw() {
      if let view = engine.view { file = view }
      if let taken = takePage()?.selection { draw(taken) }
    }

    private func draw(_ selection: NSRange) {
      drawing = true
      textView.string = text.source
      textView.setSelectedRange(text.clamped(selection))
      drawing = false
    }

    override func edit(_ range: NSRange, _ replacement: String) {
      let cursor: Int?
      if kind == .screenplay {
        if waits(range, replacement) { return }
        let edit = file.screenplayTyping(in: text, range: range, replacement: replacement)
        let made = edit.map { client.type($0, in: &text, caret: caret, of: fileId) } ?? false
        cursor = made ? edit?.cursor : nil
      } else {
        cursor = type(replacement, over: range)?.cursor
      }
      if let cursor { draw(NSRange(location: cursor, length: 0)) }
    }

    func textViewDidChangeSelection(_ notification: Notification) {
      if !drawing, let line = placeCaret()?.line { caretLines.insert(line) }
    }

    func undoManager(for view: NSTextView) -> UndoManager? { undo }

    func press(_ key: String) { textView.insertText(key, replacementRange: atSelection) }

    /// Waits until the client has read the page again after the last write, and draws it.
    func settle() async throws {
      try await until { engine.isSettled }
      redraw()
    }
  }

  private let atSelection = NSRange(location: NSNotFound, length: 0)

  extension NSTextView {
    /// One step of a composition: `marked` takes the place of what was marked.
    fileprivate func compose(_ marked: String) {
      setMarkedText(
        marked, selectedRange: NSRange(location: marked.utf16.count, length: 0),
        replacementRange: atSelection)
    }
  }

  @MainActor @Test(arguments: [("´", "é"), ("˜", "ã"), ("ˆ", "ô")], WritingSurfaceKind.allCases)
  func anAccentTypedWithADeadKeyIsOneLetterAndOneEdit(
    key: (String, String), kind: WritingSurfaceKind
  ) async throws {
    let (mark, letter) = key
    let pane = try ComposedPane("abc", kind, caretAt: 1)

    pane.textView.compose(mark)
    #expect(pane.textView.hasMarkedText())
    #expect(pane.textView.string == "a\(mark)bc")
    pane.press(letter)

    #expect(!pane.textView.hasMarkedText())
    #expect(pane.textView.string == "a\(letter)bc")
    #expect(pane.textView.selectedRange() == NSRange(location: 2, length: 0))
    try await pane.settle()
    #expect(pane.engine.text == "a\(letter)bc")
    #expect(pane.sent == [letter])
    #expect(!pane.undo.canUndo)
  }

  /// Composed over the hold of an Undo, the text would end as a key that is not taken: it does
  /// not begin.
  @MainActor @Test func nothingIsComposedUntilThePaneShowsWhatAnUndoLeft() async throws {
    let pane = try ComposedPane("abc", caretAt: 3)
    pane.press("d")
    try await pane.settle()

    let undo = pane.client.replayWritingHistory("file-1", .undo)
    pane.textView.compose("´")
    #expect(!pane.textView.hasMarkedText())
    await undo?.value
    try await pane.settle()
    pane.textView.compose("´")

    #expect(pane.textView.hasMarkedText())
    #expect(pane.textView.string == "abc´")
  }

  /// An input method goes through many texts, and ends by inserting the last one or by keeping it.
  @MainActor @Test(arguments: [true, false], WritingSurfaceKind.allCases)
  func anInputMethodWritesWhatItComposedOnce(
    inserts: Bool, kind: WritingSurfaceKind
  ) async throws {
    let pane = try ComposedPane("abc", kind, caretAt: 1)

    for marked in ["n", "に", "にh", "にほ", "にほん", "日本"] { pane.textView.compose(marked) }
    #expect(pane.textView.string == "a日本bc")
    if inserts { pane.press("日本") } else { pane.textView.unmarkText() }

    #expect(pane.textView.string == "a日本bc")
    try await pane.settle()
    #expect(pane.engine.text == "a日本bc")
    #expect(pane.sent == ["日本"])
  }

  @MainActor @Test func aPageThatArrivesDoesNotReplaceTextThatIsComposed() async throws {
    let pane = try ComposedPane("abc", caretAt: 1)

    pane.press("x")
    pane.textView.compose("´")
    try await pane.settle()
    #expect(!pane.text.holds(pane.file), "the page of the first key waits")
    #expect(pane.textView.hasMarkedText())
    #expect(pane.textView.string == "ax´bc")

    pane.press("é")
    try await pane.settle()
    #expect(pane.textView.string == "axébc")
    #expect(pane.engine.text == "axébc")
    #expect(pane.sent == ["x", "é"])
  }

  /// An agent writes while text is composed. Its page is drawn before the letter is typed, so the
  /// letter is on the caret's line of the text the document has: at its end when that got shorter.
  @MainActor
  @Test(arguments: [
    (["one, and more", "two"], "one, and more\ntéwo"), (["one", ""], "one\né"),
  ])
  func anAgentWritesWhileTextIsComposed(lines: [String], written: String) async throws {
    let pane = try ComposedPane("one\ntwo", caretAt: 5)

    pane.textView.compose("´")
    try pane.engine.rewrite(lines)
    try await pane.settle()
    #expect(pane.textView.string == "one\nt´wo")
    pane.press("é")

    #expect(pane.textView.string == written)
    try await pane.settle()
    #expect(pane.engine.text == written)
    #expect(pane.textView.string == written)
    #expect(pane.client.problem == nil)
  }

  /// What else reaches the text view meanwhile (a drop, a corrected word) is not done.
  @MainActor @Test func nothingElseIsEditedWhileTextIsComposed() throws {
    let pane = try ComposedPane("abc", caretAt: 1)

    pane.textView.compose("´")
    #expect(
      !pane.textView.shouldChangeText(in: NSRange(location: 2, length: 1), replacementString: "x"))

    #expect(pane.textView.string == "a´bc")
    #expect(pane.engine.isSettled && pane.sent.isEmpty)
  }

  /// The page that came meanwhile is drawn when the composition ends, however it does.
  @MainActor @Test func aCompositionThatIsGivenUpWritesNothing() async throws {
    let pane = try ComposedPane("abc", caretAt: 1)

    pane.press("x")
    pane.textView.compose("k")
    try await pane.settle()
    pane.textView.compose("")

    #expect(!pane.textView.hasMarkedText())
    #expect(pane.textView.string == "axbc")
    try await until { pane.text.holds(pane.file) }
    #expect(pane.textView.selectedRange() == NSRange(location: 2, length: 0))
    #expect(pane.sent == ["x"])
  }

  @MainActor @Test func aCompositionTakesThePlaceOfTheSelection() async throws {
    let pane = try ComposedPane("abc")

    pane.textView.setSelectedRange(NSRange(location: 0, length: 2))
    pane.textView.compose("´")
    #expect(pane.textView.string == "´c")
    pane.press("é")

    try await pane.settle()
    #expect(pane.textView.string == "éc")
    #expect(pane.engine.text == "éc")
    #expect(pane.sent.filter { !$0.isEmpty } == ["é"])
  }

  /// All of the page is selected and the document has more: the selection cannot be deleted, so
  /// the composition does not start, and its letter is refused like any typed there. No text is
  /// lost, on screen or in the document.
  @MainActor @Test func nothingIsComposedOverASelectionThatStays() throws {
    let pane = try ComposedPane(numberedLines(3_000), opened: 2_000)
    let shown = pane.textView.string

    pane.textView.selectAll(nil)
    pane.textView.compose("´")

    #expect(!pane.textView.hasMarkedText())
    #expect(pane.textView.string == shown)
    #expect(pane.client.problem != nil)

    pane.press("é")
    #expect(pane.textView.string == shown)
    #expect(pane.textView.selectedRange().length == shown.utf16.count, "it is still selected")
    #expect(pane.engine.isSettled && pane.sent.isEmpty)
  }

  /// Each way a composition ends is told once, and not before. Only the marked text leaves the
  /// text view, and not the text on either side of it, which no pane draws again here.
  @MainActor
  @Test(arguments: [("insert", "a日bc"), ("unmark", "aにほんbc"), ("give up", "abc")])
  func theEndOfACompositionIsTold(way: String, left: String) {
    let textView = HostFileTextView(usingTextLayoutManager: false)
    textView.string = "abc"
    var composed = 0
    textView.onComposed = { composed += 1 }
    textView.onCommit = { [weak textView] in #expect(textView?.string == "abc") }
    textView.setSelectedRange(NSRange(location: 1, length: 0))

    textView.compose("にほん")
    #expect(textView.string == "aにほんbc")
    #expect(textView.hasMarkedText())
    #expect(composed == 0)
    switch way {
    case "insert": textView.insertText("日", replacementRange: atSelection)
    case "unmark": textView.unmarkText()
    default: textView.compose("")
    }
    #expect(!textView.hasMarkedText())
    #expect(textView.string == left)
    #expect(composed == 1)
  }

  /// At the end of a line the marked text reaches past it, into the next one of the document.
  @MainActor @Test func theCaretKeepsItsLineWhileTextIsComposed() async throws {
    let pane = try ComposedPane("abc\ndef", caretAt: 3)

    for marked in ["n", "に", "にほん"] { pane.textView.compose(marked) }
    #expect(pane.placeCaret() == nil)
    pane.press("日本")

    #expect(pane.caretLines == [0])
    try await pane.settle()
    #expect(pane.engine.text == "abc日本\ndef")
  }

  @MainActor @Test func noTextIsComposedWhereTheCaretIsNot() {
    let textView = HostFileTextView(usingTextLayoutManager: false)
    textView.onCompose = { true }
    textView.compose("´")
    #expect(!textView.hasMarkedText())
    #expect(textView.string.isEmpty)
  }

  /// The code pane makes the edit itself, with every caret.
  @MainActor private final class CodeText: HostFileTextView {
    var typed: [(text: String, ranges: [NSRange])] = []
    /// The code pane says that the deletion is done with, also when it made none.
    override func deleteBackward(_ sender: Any?) {}
    override func types(_ text: String, over ranges: [NSRange]) -> Bool {
      typed.append((text, ranges))
      return true
    }
  }

  @MainActor @Test func aViewThatTypesByItselfIsHandedTheComposedTextOnce() {
    let textView = CodeText(usingTextLayoutManager: false)
    textView.string = "abc"
    textView.setSelectedRange(NSRange(location: 1, length: 0))

    textView.compose("´")
    #expect(textView.typed.isEmpty)
    textView.insertText("é", replacementRange: atSelection)

    #expect(textView.typed.map(\.text) == ["é"])
    #expect(textView.typed.map(\.ranges) == [[NSRange(location: 1, length: 0)]])
    #expect(textView.string == "abc")
  }

  /// A selection the code pane could not delete stays, with its text, and nothing is composed.
  @MainActor @Test func aViewThatTypesByItselfComposesNothingOverASelectionThatStays() {
    let textView = CodeText(usingTextLayoutManager: false)
    textView.string = "abc"
    textView.setSelectedRange(NSRange(location: 0, length: 2))

    textView.compose("´")
    #expect(!textView.hasMarkedText())
    #expect(textView.string == "abc")
    textView.insertText("é", replacementRange: atSelection)

    #expect(textView.typed.map(\.text) == ["é"], "the pane decides about the letter")
    #expect(textView.typed.map(\.ranges) == [[NSRange(location: 0, length: 2)]])
    #expect(textView.string == "abc")
  }
#endif
