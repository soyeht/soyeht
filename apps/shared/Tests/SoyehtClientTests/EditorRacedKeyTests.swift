import Foundation
import SoyehtProtocol
import Testing

@testable import SoyehtClient

// A key typed while connected on a text another writer changed meanwhile (contract 09, item 14a).

/// A key, or the join of two lines, on the text another writer made of `old`.
struct RacedKey: Sendable, CustomTestStringConvertible {
  let testDescription: String
  var old = ["one", "two", "three"]
  let new: [String]
  var start: [UInt32]
  var end: [UInt32]?
  /// The engine's text; nil when the edit has no sure place in `new`.
  var made: [String]?

  var edit: TextEdit {
    let end = end ?? start
    return TextEdit(
      range: TextRange(
        start: TextPosition(line: start[0], column: start[1]),
        end: TextPosition(line: end[0], column: end[1])), text: self.end == nil ? "!" : "")
  }
}

private let racedKeys = [
  RacedKey(
    testDescription: "before the change", new: ["one", "two", "new", "three"], start: [0, 3],
    made: ["one!", "two", "new", "three"]),
  RacedKey(
    testDescription: "right above the lines that were added", new: ["one", "two", "new", "three"],
    start: [1, 3], made: ["one", "two!", "new", "three"]),
  RacedKey(
    testDescription: "after lines that were added", new: ["zero", "half", "one", "two", "three"],
    start: [2, 5], made: ["zero", "half", "one", "two", "three!"]),
  RacedKey(
    testDescription: "after a line that was removed", new: ["two", "three"], start: [2, 5],
    made: ["two", "three!"]),
  RacedKey(
    testDescription: "after a line that was changed", new: ["1", "two", "three"], start: [2, 5],
    made: ["1", "two", "three!"]),
  RacedKey(
    testDescription: "on the line that changed", new: ["one", "2", "three"], start: [1, 3]),
  RacedKey(testDescription: "on a line that was removed", new: ["one", "three"], start: [1, 3]),
  RacedKey(
    testDescription: "across the change", new: ["one", "new", "two", "three"], start: [0, 3],
    end: [1, 0]),
  RacedKey(
    testDescription: "a join after the change", new: ["new", "one", "two", "three"],
    start: [1, 3], end: [2, 0], made: ["new", "one", "twothree"]),
  RacedKey(
    testDescription: "on a lone brace below another function",
    old: ["a {", "}", "b {", "}"], new: ["n {", "}", "a {", "}", "b {", "}"], start: [1, 1],
    made: ["n {", "}", "a {", "}!", "b {", "}"]),
  RacedKey(
    testDescription: "on a blank line beside a paragraph that was added",
    old: ["a", "", "b"], new: ["a", "", "x", "", "b"], start: [1, 0]),
]

@MainActor @Test(arguments: racedKeys)
func aKeyGoesOnTheLineItWasTypedOnOrNowhere(key: RacedKey) async throws {
  let engine = FakeFileEngine(lines: key.old)
  try await engine.open()
  engine.changeOnDisk(key.new)
  engine.client.enqueueEditorEdits(fileId: "file-1", edits: [key.edit])
  await engine.client.settleEditorWrites("file-1")

  #expect(engine.lines == key.made ?? key.new)
  if let made = key.made {
    #expect(engine.shown == made)
    #expect(engine.view?.takesEdits == true)
    #expect(engine.writes.map(\.base) == ["1", "2"])
    #expect(Set(engine.writes.map(\.key)).count == 2)
  } else {
    // The text stays as it was typed, and typing is paused.
    #expect(engine.shown == (key.end == nil ? key.typed : ["onetwo", "three"]))
    #expect(engine.view?.takesEdits == false)
    #expect(engine.pauseText?.hasPrefix(ClientPolicy.editorEditsStale) == true)
  }
  #expect(engine.client.problem == nil)
}

extension RacedKey {
  fileprivate var typed: [String] {
    var lines = old
    lines[Int(start[0])] += "!"
    return lines
  }
}

/// Keys typed one after the other, a Return among them, while the engine's new text is read.
@MainActor @Test func whatIsTypedMeanwhileGoesWithTheKey() async throws {
  let engine = FakeFileEngine(lines: ["one", "two", "three"])
  try await engine.open()
  engine.changeOnDisk(["zero", "one", "two", "three"])
  engine.beforeAnswer = (
    .fileRead,
    {
      engine.type("\n", line: 1, column: 4)
      engine.type("?", line: 2, column: 0)
    }
  )
  engine.type("!", line: 1, column: 3)
  await engine.client.settleEditorWrites("file-1")
  #expect(engine.lines == ["zero", "one", "two!", "?", "three"])
  #expect(engine.shown == engine.lines)
}

extension FakeFileEngine {
  /// Another writer's text is saved and the client hears of it. Its page is not read yet, and is not
  /// before the caller waits for something.
  fileprivate func saveOfAnother(_ text: [String]) throws {
    let before = shown
    changeOnDisk(text)
    try client.applyEditorEvent(
      .fileSaved,
      .encoded(
        FileSavedEvent(
          eventId: "1", at: "", file: document,
          by: FileAuthor(actor: Actor(role: .human_local, client: "other"), name: "other"))))
    #expect(view?.file.revision == "\(revision)" && shown == before)
  }
}

/// The engine says that the file was saved before the key: the key still names the text it was
/// typed on.
@MainActor @Test func aKeyAfterTheNewsOfASaveKeepsTheRevisionOfItsText() async throws {
  let engine = FakeFileEngine(lines: ["one", "two"])
  try await engine.open()
  try engine.saveOfAnother(["zero", "one", "two"])
  engine.type("!", line: 1, column: 3)
  await engine.client.settleEditorWrites("file-1")
  #expect(engine.writes.map(\.base) == ["1", "2"])
  #expect(engine.lines == ["zero", "one", "two!"])
}

/// The same when the line of the key is the one that changed: the place it names is of the old line.
@MainActor @Test func aKeyThatRacesASavedChangeIsNotPutInAnotherPlace() async throws {
  let engine = FakeFileEngine(lines: ["one", "two"])
  try await engine.open()
  try engine.saveOfAnother(["not one", "two"])
  engine.type("!", line: 0, column: 3)
  await engine.client.settleEditorWrites("file-1")
  #expect(engine.writes.map(\.base) == ["1"])
  #expect(engine.lines == ["not one", "two"])
  #expect(engine.shown == ["one!", "two"])
  #expect(engine.view?.takesEdits == false)
}

/// Another writer that never stops: the edits are put on its text twice, and the third refusal
/// pauses the pane.
@MainActor @Test(arguments: [2, 3])
func threeRefusalsInARowPauseThePane(changes: Int) async throws {
  let engine = FakeFileEngine(lines: ["one"])
  try await engine.open()
  var made = 0
  @MainActor func change() {
    made += 1
    engine.changeOnDisk(["new"] + engine.lines)
    if made < changes { engine.beforeAnswer = (.fileRead, change) }
  }
  change()
  engine.type("!", line: 0, column: 3)
  await engine.client.settleEditorWrites("file-1")
  let news = Array(repeating: "new", count: changes)
  #expect(engine.writes.map(\.base) == ["1", "2", "3"])
  #expect(engine.lines == news + [changes == 2 ? "one!" : "one"])
  #expect(engine.view?.takesEdits == (changes == 2))
  // What was typed is on screen either way.
  #expect(engine.shown.last == "one!")

  // An edit that is taken starts the count again.
  guard changes == 2 else { return }
  (made, engine.dirty) = (0, false)
  change()
  engine.type("?", line: 2, column: 4)
  await engine.client.settleEditorWrites("file-1")
  #expect(engine.lines.last == "one!?")
}

/// What waited for a connection keeps its pause, also when it was typed before that one ended.
@MainActor @Test func aKeyThatWaitedForAConnectionIsNotPutOnAnotherText() async throws {
  let engine = FakeFileEngine(lines: ["one", "two"])
  try await engine.open()
  engine.type("!", line: 1, column: 3)
  engine.client.disconnect()
  engine.changeOnDisk(["zero", "one", "two"])
  try await engine.connect()
  #expect(engine.lines == ["zero", "one", "two"])
  #expect(engine.shown == ["one", "two!"])
  #expect(engine.view?.takesEdits == false)
}

/// The person has not seen that the disk has another text: nothing is put over it.
@MainActor @Test func aKeyIsNotPutOnATextInConflict() async throws {
  let engine = FakeFileEngine(lines: ["one"])
  try await engine.open()
  engine.changeOnDisk(["zero", "one"])
  engine.conflicted = true
  engine.type("!", line: 0, column: 3)
  await engine.client.settleEditorWrites("file-1")
  #expect(engine.lines == ["zero", "one"])
  #expect(engine.view?.takesEdits == false)
}

/// A read that cannot be shown keeps the queue's acknowledged edits so a later placing still
/// compares the text the unacknowledged edit was typed on.
@MainActor @Test func aRejectedReadKeepsAcknowledgedEditsForPlacing() async throws {
  let engine = FakeFileEngine(lines: ["one", "two"])
  try await engine.open()
  engine.type("!", line: 0, column: 3)
  await engine.client.settleEditorWrites("file-1")
  engine.client.invalidateEditorRefresh("file-1")

  engine.unreadableAnswer = ClientFailure.invalidFrame
  engine.type("?", line: 0, column: 4)
  await engine.client.settleEditorWrites("file-1")

  engine.dirty = false
  engine.changeOnDisk(["zero", "one!", "two"])
  let read = try engine.page(from: 0, count: 10)
  #expect(engine.client.pageKeepingEdits(read) == nil)

  let queue = try #require(engine.client.editorWriteQueues["file-1"])
  #expect(queue.acknowledged == 1)
  let placed = try #require(queue.placed(on: read))
  #expect(placed.queue.shown(in: read)?.lines.map(\.text) == ["zero", "one!?", "two"])
}

#if os(macOS)
  /// On a page of a longer file the lines outside it are not known: a line that looks like others is
  /// not taken for one of them.
  @Test func aLineOfALongFileIsPlacedOnlyWhereItCannotBeAnother() {
    func page(_ lines: [String], total: UInt32) -> FileReadResult {
      var page = largeFilePage(total: total, from: 100)
      page.lines = lines.enumerated().map {
        EditorLine(line: 100 + UInt32($0.offset), text: $0.element, highlights: [])
      }
      page.toLine = 100 + UInt32(lines.count)
      return page
    }
    let old = page(["}", "", "}", "", "a", "b", "c", "d"], total: 5_000)
    // Two lines were added above the page.
    let above = EditorTextChange(
      from: old, to: page(["x", "y", "}", "", "}", "", "a", "b"], total: 5_002))
    #expect(above.shift(of: 105...105) == 2)
    // The change is below the page.
    let below = EditorTextChange(from: old, to: page(old.lines.map(\.text), total: 5_002))
    #expect(below.shift(of: 105...105) == 0)
    #expect(below.shift(of: 100...100) == nil)
    // `c` is not on the page that was read.
    #expect(above.shift(of: 106...106) == nil)
  }

  /// A caret off the screen, and the keys that wait for its page, go with their line too, once.
  @MainActor @Test func aCaretOffTheScreenFollowsItsLine() throws {
    let client = EngineClient(socket: "/tmp/sn-raced-key.sock")
    let caret = EditorCaretKeeper()
    caret.follow("file-1", in: client)
    let far = largeFilePage(total: 9_000, from: 4_000)
    func draw(_ move: EditorLineMove?) {
      _ = caret.selections(
        in: far, previous: [NSRange(location: 0, length: 0)], text: "a\nb", from: 10,
        lineMove: move)
    }
    draw(nil)
    #expect(caret.away?.line == 10)
    let move = EditorLineMove(page: 7, from: 4, by: 3)
    draw(move)
    draw(move)
    #expect(caret.away?.line == 13)
    draw(EditorLineMove(page: 8, from: 14, by: 3))
    #expect(caret.away?.line == 13)
  }

  /// The next key goes after the last one, on the same line of the new text.
  @MainActor @Test(arguments: [true, false])
  func theCaretMovesWithTheKey(wraps: Bool) async throws {
    let lines = numberedLines(30).components(separatedBy: "\n")
    let added = ["a", "b"]
    var below = lines
    below.insert(contentsOf: added, at: 25)
    let changes: [([String], Int)] = [
      (added + lines, 22), (Array(lines.dropFirst(3)), 17), (below, 20),
    ]
    for (new, line) in changes {
      let surface = try await CaretSurface(lines.joined(separator: "\n"), wraps: wraps)
      try surface.click(line: 20, column: 4)
      surface.engine.change(to: new.joined(separator: "\n"))
      surface.type("AB")
      try await surface.settle(revision: 4)
      #expect(surface.position == [UInt32(line), 6])
      surface.type("C")
      try await surface.settle(revision: 5)
      var expected = new
      expected[line] = "lineABC 21"
      #expect(surface.engine.lines == expected)
      #expect(surface.position == [UInt32(line), 7])
    }
  }

  @MainActor @Test(arguments: WritingSurfaceKind.allCases)
  func theCaretOfAWritingPaneMovesWithTheKey(kind: WritingSurfaceKind) async throws {
    let pane = try WritingSurface("one\ntwo", kind)
    pane.engine.change(to: "zero\none\ntwo")
    try pane.type("!")
    try await pane.settle()
    #expect(pane.engine.text == "zero\none\ntwo!")
    #expect(pane.source == pane.engine.text)
    #expect(pane.caret == [2, 4])
    try pane.type("?")
    try await pane.settle()
    #expect(pane.engine.text == "zero\none\ntwo!?")
  }
#endif
