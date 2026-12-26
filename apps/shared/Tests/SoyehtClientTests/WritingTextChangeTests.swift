import Foundation
import SoyehtProtocol
import Testing

@testable import SoyehtClient

// What the iPhone and the iPad send of a text view that changes its text by itself. The text view
// is a stand-in: these tests hold the rule, and say nothing of what UIKit calls.

#if os(macOS)
  /// A text view that makes its own changes, and tells of them as UIKit may: it asks first or it
  /// does not (`asks`), and says afterwards that its text changed.
  @MainActor private final class StandInTextView: WritingTextView {
    var shownText = ""
    var shownSelection = NSRange()
    private(set) var marked: NSRange?
    let asks: Bool
    var mayCompose: () -> Bool = { true }
    var mayChange: (NSRange, String) -> Bool = { _, _ in true }
    var changed: () -> Void = {}
    var composed: () -> Void = {}

    var hasComposition: Bool { marked != nil }

    init(asks: Bool) { self.asks = asks }

    func takeEdits(as file: EditorFileView) {}

    /// Draws a text of the document.
    func draw(_ text: String, _ selection: NSRange) {
      (shownText, shownSelection) = (text, selection)
    }

    /// A key, or the end of a composition that inserts its text.
    func insert(_ text: String) { replace(marked ?? shownSelection, with: text) }

    /// One step of a composition: `text` takes the place of what was marked.
    func compose(_ text: String) {
      let range = marked ?? shownSelection
      guard marked != nil || mayCompose() else { return }
      marked = range
      guard !asks || mayChange(range, text) else { return }
      put(text, in: range)
      marked = text.isEmpty ? nil : NSRange(location: range.location, length: text.utf16.count)
      changed()
      if marked == nil { composed() }
    }

    /// The composition ends with the text it has.
    func unmark() {
      endSilently()
      composed()
    }

    /// The composition ends and nothing says so.
    func endSilently() { marked = nil }

    func replace(_ range: NSRange, with text: String) {
      guard !asks || mayChange(range, text) else { return }
      marked = nil
      put(text, in: range)
      changed()
    }

    /// A change away from the caret, which keeps its place in the text.
    func correct(_ word: String, to text: String) {
      let (range, caret) = ((shownText as NSString).range(of: word), shownSelection.location)
      put(text, in: range)
      shownSelection.location = caret + text.utf16.count - word.utf16.count
      changed()
    }

    private func put(_ text: String, in range: NSRange) {
      shownText = (shownText as NSString).replacingCharacters(in: range, with: text)
      shownSelection = NSRange(location: range.location + text.utf16.count, length: 0)
    }
  }

  /// A writing pane of the phone, without its look.
  @MainActor private final class PhonePane: WritingChangeCoordinator {
    let kind: WritingSurfaceKind
    let engine: TextEngine
    let textView: StandInTextView
    let caret = EditorCaretKeeper()
    var text = WritingViewportText()
    private(set) var file: EditorFileView

    var client: EngineClient { engine.client }

    init(
      _ text: String, _ kind: WritingSurfaceKind = .text, opened: UInt32 = 200, asks: Bool = true,
      caretAt location: Int = 0
    ) throws {
      self.kind = kind
      textView = StandInTextView(asks: asks)
      engine = try TextEngine(text, opened: opened)
      file = try #require(engine.view)
      textView.mayCompose = { [weak self] in self?.mayCompose() ?? true }
      textView.mayChange = { [weak self] in self?.mayChange($0, $1) ?? true }
      textView.changed = { [weak self] in self?.sendChange() }
      textView.composed = { [weak self] in
        self?.sendChange()
        Task { self?.redraw() }
      }
      redraw()
      textView.shownSelection = NSRange(location: location, length: 0)
    }

    func takePalette() {}

    func redraw() {
      if let view = engine.view { file = view }
      if let taken = takePage()?.selection { render(selection: taken) }
    }

    func render(selection: NSRange) { textView.draw(text.source, text.clamped(selection)) }

    func edit(_ range: NSRange, _ replacement: String) {
      let cursor = write(replacement, over: range, as: kind)
      // The page of a screenplay is drawn again for each edit.
      guard let cursor, kind == .screenplay || !showsDocument else { return }
      render(selection: NSRange(location: cursor, length: 0))
    }

    func settle() async throws {
      try await until { engine.isSettled }
      redraw()
    }
  }

  private let kindsAndAnswers: [(WritingSurfaceKind, Bool)] = [
    (.text, true), (.text, false), (.screenplay, true), (.screenplay, false),
  ]

  @MainActor @Test(arguments: kindsAndAnswers)
  func anAccentComposedOnAPhoneIsOneEdit(kind: WritingSurfaceKind, asks: Bool) async throws {
    let pane = try PhonePane("abc", kind, asks: asks, caretAt: 1)

    pane.textView.compose("´")
    #expect(pane.textView.shownText == "a´bc")
    pane.textView.insert("é")

    #expect(pane.textView.shownText == "aébc")
    #expect(pane.textView.shownSelection == NSRange(location: 2, length: 0))
    try await pane.settle()
    #expect(pane.engine.text == "aébc")
    #expect(pane.engine.sent == ["é"])
  }

  @MainActor @Test(arguments: kindsAndAnswers)
  func anInputMethodOfAPhoneWritesOnce(kind: WritingSurfaceKind, asks: Bool) async throws {
    let pane = try PhonePane("INT. \nabc", kind, asks: asks, caretAt: 5)

    for marked in ["n", "に", "にh", "にほ", "にほん", "日本"] { pane.textView.compose(marked) }
    pane.textView.unmark()

    #expect(pane.textView.shownText == "INT. 日本\nabc")
    try await pane.settle()
    #expect(pane.engine.text == "INT. 日本\nabc")
    #expect(pane.engine.sent == ["日本"])
  }

  @MainActor @Test(arguments: kindsAndAnswers)
  func aPageDoesNotReplaceTextThatAPhoneComposes(
    kind: WritingSurfaceKind, asks: Bool
  ) async throws {
    let pane = try PhonePane("abc", kind, asks: asks, caretAt: 1)

    pane.textView.insert("x")
    pane.textView.compose("´")
    try await pane.settle()
    #expect(!pane.text.holds(pane.file), "the page of the first key waits")
    #expect(pane.textView.shownText == "ax´bc")
    #expect(pane.textView.hasComposition)

    pane.textView.insert("é")
    try await pane.settle()
    #expect(pane.textView.shownText == "axébc")
    #expect(pane.engine.text == "axébc")
    #expect(pane.engine.sent == ["x", "é"])
  }

  @MainActor @Test func aCompositionThatAPhoneGivesUpWritesNothing() async throws {
    let pane = try PhonePane("abc", caretAt: 1)

    pane.textView.insert("x")
    pane.textView.compose("k")
    try await pane.settle()
    pane.textView.compose("")

    try await until { pane.text.holds(pane.file) }
    #expect(pane.textView.shownText == "axbc")
    #expect(pane.engine.sent == ["x"])
  }

  /// The pane then sends what is on screen when the text view gives the keyboard away.
  @MainActor @Test(arguments: [WritingSurfaceKind.text, .screenplay])
  func aCompositionThatEndsWithoutAWordIsNotLeftOnTheScreen(
    kind: WritingSurfaceKind
  ) async throws {
    let pane = try PhonePane("abc", kind, caretAt: 1)

    pane.textView.compose("に")
    pane.textView.endSilently()
    #expect(pane.engine.sent.isEmpty)
    pane.sendChange()

    try await pane.settle()
    #expect(pane.engine.text == "aにbc")
    #expect(pane.textView.shownText == "aにbc")
    #expect(pane.engine.sent == ["に"])
  }

  /// The agent's page is drawn first, so the letter is on the caret's line of the text the document
  /// has: at its end when that got shorter. A selection it took the place of is gone from there.
  @MainActor
  @Test(arguments: [
    (["one, and more", "two"], 0, "one, and more\ntéwo"), (["one", ""], 0, "one\né"),
    (["one, and more", "two"], 1, "one, and more\ntéo"),
  ])
  func anAgentWritesWhileAPhoneComposes(
    lines: [String], selected: Int, written: String
  ) async throws {
    for kind in [WritingSurfaceKind.text, .screenplay] {
      let pane = try PhonePane("one\ntwo", kind, caretAt: 5)
      pane.textView.shownSelection.length = selected

      pane.textView.compose("´")
      try pane.engine.rewrite(lines)
      try await pane.settle()
      #expect(pane.textView.hasComposition && !pane.text.holds(pane.file))
      pane.textView.insert("é")

      #expect(pane.textView.shownText == written)
      #expect(
        pane.textView.shownSelection.location == (written as NSString).range(of: "é").location + 1)
      try await pane.settle()
      #expect(pane.engine.text == written)
      #expect(pane.engine.sent == ["é"])
      #expect(pane.client.problem == nil)
    }
  }

  /// A pane that composes at line 10, which then leaves the page: at its start, or over all of it.
  @MainActor private func composesOffThePage(selects: Bool) throws -> PhonePane {
    let pane = try PhonePane(numberedLines(3_000), opened: 2_000)
    var place = try #require(pane.text.range(fromLine: 10, throughLine: 10))
    if !selects { place.length = 0 }
    pane.textView.shownSelection = place
    pane.textView.compose("´")
    pane.client.acceptEditorRead(try pane.engine.page(from: 1_000))
    pane.redraw()
    return pane
  }

  /// The caret's line went off the page: the letter waits for the page that has it.
  @MainActor @Test func aLetterComposedForALineThatLeftThePageIsNotLost() async throws {
    let pane = try composesOffThePage(selects: false)
    pane.textView.insert("é")
    #expect(!pane.textView.shownText.contains("é"))

    try await until {
      pane.redraw()
      return pane.engine.isSettled && !pane.engine.sent.isEmpty
    }
    #expect(pane.engine.text.contains("line 10\néline 11\n"))
    #expect(pane.engine.sent == ["é"])
  }

  /// Nothing was written to a line that left the page, which the person is told, and the caret's
  /// page comes back.
  @MainActor private func isToldAndNotMade(_ pane: PhonePane) async throws {
    #expect(pane.client.problem == ClientPolicy.editorKeysNotTyped)
    try await until {
      pane.redraw()
      return pane.caret.away == nil
    }
    #expect(pane.engine.isSettled && pane.engine.sent.isEmpty)
    #expect(pane.engine.text == numberedLines(3_000))
    #expect(pane.textView.shownText.hasPrefix("line 1\n"))
  }

  /// Text composed over a selection takes its place, or takes it away when it is given up.
  @MainActor @Test(arguments: ["", "é"])
  func aChangeOfALineThatLeftThePageIsToldAndNotMade(composed: String) async throws {
    let pane = try composesOffThePage(selects: true)
    pane.textView.compose(composed)
    if !composed.isEmpty { pane.textView.unmark() }
    try await isToldAndNotMade(pane)
    #expect(
      pane.textView.shownSelection.location
        == pane.text.range(fromLine: 10, throughLine: 10)?.location)
  }

  /// A mark typed onto a letter changes that letter. Sent for a line that left the page it would
  /// write the letter a second time.
  @MainActor @Test func aMarkPutOnALetterOfALineThatLeftThePageDoublesNoLetter() async throws {
    let pane = try PhonePane(numberedLines(3_000), opened: 2_000)
    let line = try #require(pane.text.range(fromLine: 10, throughLine: 10))
    pane.textView.shownSelection = NSRange(location: line.location + 4, length: 0)
    pane.textView.compose("\u{301}")
    pane.client.acceptEditorRead(try pane.engine.page(from: 1_000))
    pane.redraw()
    pane.textView.unmark()
    try await isToldAndNotMade(pane)
  }

  /// A word that was corrected, a candidate that was chosen, dictated text: nobody asked.
  @MainActor @Test(arguments: [WritingSurfaceKind.text, .screenplay])
  func aChangeNobodyAskedAboutIsNotLost(kind: WritingSurfaceKind) async throws {
    let pane = try PhonePane("teh cat sat", kind, asks: false, caretAt: 11)

    pane.textView.correct("teh", to: "the")
    #expect(pane.textView.shownSelection == NSRange(location: 11, length: 0))
    pane.textView.insert(" down")

    try await pane.settle()
    #expect(pane.engine.text == "the cat sat down")
    #expect(pane.textView.shownText == "the cat sat down")
    #expect(pane.engine.sent == ["he", " down"])
  }

  /// An Undo would move where the composed text goes. It is asked for again once that is written.
  @MainActor @Test(arguments: [WritingSurfaceKind.text, .screenplay])
  func aPhoneAsksForNoUndoWhileItComposes(kind: WritingSurfaceKind) async throws {
    let pane = try PhonePane("abc", kind, caretAt: 3)
    pane.textView.insert("d")
    try await pane.settle()
    pane.engine.history.pause()

    pane.textView.compose("´")
    #expect(pane.replayHistory(.undo) == nil)
    #expect(pane.textView.hasComposition && pane.textView.shownText == "abcd´")
    pane.textView.insert("é")
    try await pane.settle()
    #expect(pane.engine.text == "abcdé" && pane.engine.replays.isEmpty)

    await pane.replayHistory(.undo)?.value
    try await pane.settle()
    #expect(pane.engine.text == "abcd" && pane.textView.shownText == "abcd")
  }

  /// Until the pane shows what an Undo left, nothing is composed or typed, asked about or not.
  @MainActor @Test(arguments: kindsAndAnswers)
  func aPhoneTakesNothingUntilItShowsWhatAnUndoLeft(
    kind: WritingSurfaceKind, asks: Bool
  ) async throws {
    let pane = try PhonePane("abc", kind, asks: asks, caretAt: 3)
    pane.textView.insert("d")
    try await pane.settle()

    let undo = pane.replayHistory(.undo)
    pane.textView.compose("´")
    #expect(!pane.textView.hasComposition)
    pane.textView.insert("x")
    #expect(pane.textView.shownText == "abcd")
    await undo?.value
    try await pane.settle()
    #expect(pane.engine.text == "abc" && pane.textView.shownText == "abc")

    pane.textView.compose("´")
    #expect(pane.textView.hasComposition)
  }

  /// The composition ended without a word. The Undo takes that text back, not the words before it.
  @MainActor @Test func anUndoOfAPhoneFirstSendsWhatIsOnlyOnTheScreen() async throws {
    let pane = try PhonePane("abc", caretAt: 1)
    pane.textView.insert("x")
    try await pane.settle()
    pane.engine.history.pause()
    pane.textView.compose("に")
    pane.textView.endSilently()

    await pane.replayHistory(.undo)?.value
    try await pane.settle()
    #expect(pane.engine.sent == ["x", "に"])
    #expect(pane.engine.text == "axbc" && pane.textView.shownText == "axbc")
  }

  /// All of the page is selected and the document has more. The text view asks before a key and
  /// before a composition, and may do neither.
  @MainActor @Test func aPhoneTypesNothingOverAllOfAPart() throws {
    let pane = try PhonePane(numberedLines(3_000), opened: 2_000)
    let shown = pane.textView.shownText

    for composes in [true, false] {
      pane.textView.shownSelection = NSRange(location: 0, length: shown.utf16.count)
      if composes { pane.textView.compose("´") } else { pane.textView.insert("a") }
      #expect(pane.textView.shownText == shown)
      #expect(!pane.textView.hasComposition)
    }
    #expect(pane.engine.isSettled && pane.engine.sent.isEmpty)
    #expect(pane.client.problem != nil)
    // The text view is told no before it changes anything, not only put right afterwards.
    #expect(!pane.mayChange(NSRange(location: 0, length: shown.utf16.count), "a"))
  }

  /// The document does not take it: the text view gets the text of the document back.
  @MainActor @Test func aRefusedChangeGoesOffTheScreen() throws {
    let pane = try PhonePane(numberedLines(3_000), opened: 2_000, asks: false)
    let shown = pane.textView.shownText

    pane.textView.replace(NSRange(location: 0, length: shown.utf16.count), with: "")

    #expect(pane.textView.shownText == shown)
    #expect(pane.engine.isSettled && pane.engine.sent.isEmpty)
  }
#endif

@Test(arguments: [
  // One more of the same letter: the new one is before the caret.
  ("aaa", "aaaa", 2, NSRange(location: 1, length: 0), "a"),
  ("teh cat", "the cat", 7, NSRange(location: 1, length: 2), "he"),
  ("abc", "", 0, NSRange(location: 0, length: 3), ""),
  ("", "é", 1, NSRange(location: 0, length: 0), "é"),
  // The two share a half of what each is stored as.
  ("a😀b", "a😁b", 3, NSRange(location: 1, length: 2), "😁"),
  ("😀", "\u{1FA00}", 2, NSRange(location: 0, length: 2), "\u{1FA00}"),
  // An accent on its letter is stored otherwise than the letter with it.
  ("e\u{301}", "\u{e9}", 1, NSRange(location: 0, length: 2), "\u{e9}"),
  // An accent put on a letter that is there: the letter goes with it.
  ("cafe", "cafe\u{301}", 5, NSRange(location: 3, length: 1), "e\u{301}"),
])
func theChangeOfATextIsWhatLiesBetweenWhatItKeeps(
  old: String, new: String, caret: Int, range: NSRange, replacement: String
) throws {
  let text = WritingViewportText(source: old)
  let change = try #require(text.change(to: new, caret: caret))
  #expect(change.range == range)
  #expect(change.text == replacement)
  #expect((old as NSString).replacingCharacters(in: change.range, with: change.text) == new)
  #expect(text.change(to: old, caret: 0) == nil)
}
