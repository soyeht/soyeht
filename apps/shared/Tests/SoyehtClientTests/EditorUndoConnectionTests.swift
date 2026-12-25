import Foundation
import SoyehtProtocol
import Testing

@testable import SoyehtClient

/// What the Mac's code view does with undo, redo and a key, on the page the client holds.
@MainActor private final class HistoryPane {
  let engine = FakeFileEngine(lines: ["one"])
  let history = EditorHistoryKeys()
  private(set) var nothingToDo = 0
  /// The first line on screen, and the page it was drawn from.
  private(set) var text = "one"
  private var drawn: UInt64 = 0

  /// A file with "!" and "?" typed after "one", each a step of the history.
  init() async throws {
    engine.keepsHistory = true
    try await engine.open()
    history.follow("file-1", in: engine.client)
    // Nobody types in a page that is not on screen. The app's view never draws the page a key was
    // typed over again: it remembers that one (`EditorCaretKeeper.edited`), and a page that comes
    // later, by a reload or the next connection, has the key in it.
    draw()
    for key in ["!", "?"] {
      type(key)
      await engine.client.settleEditorWrites("file-1")
    }
    #expect(engine.lines == ["one!?"])
  }

  func press(_ direction: EditorHistoryDirection, times: Int = 1) {
    for _ in 0..<times { history.replay(direction) { self.nothingToDo += 1 } }
  }

  func type(_ text: String) {
    let key: EditorHistoryKeys.Key = {
      self.engine.type(text, line: 0, column: UInt32(self.text.utf16.count))
      self.text += text
      return true
    }
    if !history.holds(key) { _ = key() }
  }

  func draw() {
    guard let page = engine.view?.pageRead else { return }
    if page > drawn { (text, drawn) = (engine.shown[0], page) }
    history.drew(page: page, target: engine.client.editorNavigationTarget?.id)
  }

  /// Draws what the client has until nothing waits.
  func rests() async -> Bool {
    let done = await settle {
      self.draw()
      return !self.history.isBusy
    }
    await engine.client.settleEditorWrites("file-1")
    return done
  }

  var notice: String? {
    engine.view.flatMap { engine.client.editorConnectionNotice($0, caret: nil) }
  }
}

/// A frozen engine keeps what it is sent and does it when it goes on; one that is gone does not
/// answer at all. The person sees nothing change either way, so nothing may change later.
@MainActor @Test(arguments: [true, false])
func undoAndRedoAreNeverDoneLaterWhenTheEngineDoesNotAnswer(frozen: Bool) async throws {
  let pane = try await HistoryPane()
  let engine = pane.engine
  #expect(await settle { engine.shown == ["one!?"] })
  engine.freeze()
  if !frozen { engine.client.disconnect() }

  pane.press(.undo, times: 10)
  pane.press(.redo, times: 5)
  #expect(await pane.rests())
  #expect(pane.text == "one!?")
  #expect(pane.notice == ClientPolicy.editorCommandNotDone)
  #expect(engine.client.problem == nil)

  engine.thaw()
  try await engine.connect()
  #expect(await pane.rests())
  #expect(engine.lines == ["one!?"])
  #expect(pane.text == "one!?")
  #expect(pane.notice == nil)
  #expect(pane.nothingToDo == 0)
}

@MainActor @Test func withTheEngineThereEveryPressIsDoneInItsOrder() async throws {
  let pane = try await HistoryPane()
  pane.press(.undo, times: 10)
  #expect(await pane.rests())
  #expect(pane.engine.lines == ["one"])
  #expect(pane.engine.shown == ["one"])
  #expect(pane.nothingToDo == 8)

  pane.press(.redo, times: 5)
  pane.press(.undo)
  #expect(await pane.rests())
  #expect(pane.engine.lines == ["one!"])
  #expect(pane.engine.shown == ["one!"])
  #expect(pane.nothingToDo == 11)
  #expect(pane.notice == nil)
}

/// A key held down asks as fast as the system repeats it: what it adds to a step that is not done
/// would go on after the person let go.
@MainActor @Test func aKeyHeldDownAddsNoPressToOneThatIsNotDone() async throws {
  let pane = try await HistoryPane()
  pane.press(.undo)
  pane.history.replay(.undo, isRepeat: true)
  #expect(await pane.rests())
  #expect(pane.engine.lines == ["one!"])
  pane.history.replay(.undo, isRepeat: true)
  #expect(await pane.rests())
  #expect(pane.engine.lines == ["one"])
}

@MainActor @Test func aKeyTypedBehindAnUndoGoesOnTheTextItLeaves() async throws {
  let pane = try await HistoryPane()
  pane.press(.undo)
  pane.type("x")
  pane.type("y")
  #expect(await pane.rests())
  #expect(pane.engine.lines == ["one!xy"])
}

@MainActor @Test func aKeyTypedBehindARedoWithNothingToRedoIsTyped() async throws {
  let pane = try await HistoryPane()
  pane.press(.redo)
  pane.type("x")
  #expect(await pane.rests())
  pane.type("y")
  #expect(await pane.rests())
  #expect(pane.engine.lines == ["one!?xy"])
  #expect(pane.nothingToDo == 1)
}

@MainActor @Test func aKeyTypedBehindAnUndoThatIsNotDoneIsKept() async throws {
  let pane = try await HistoryPane()
  let engine = pane.engine
  #expect(await settle { engine.shown == ["one!?"] })
  engine.freeze()
  pane.press(.undo)
  pane.type("x")
  pane.press(.undo)
  #expect(await pane.rests())
  #expect(engine.shown == ["one!?x"])
  // The key is the last thing the person did, and it is kept.
  #expect(pane.notice == ClientPolicy.editorNotConnected)

  engine.thaw()
  try await engine.connect()
  #expect(engine.lines == ["one!?x"])
  #expect(engine.shown == ["one!?x"])
}

/// The engine stops between its answer and the undo: nobody here can know whether it was done.
@MainActor @Test func anUndoWithoutAnAnswerIsSaidToBeUncertainAndTheNextIsNotDone() async throws {
  let pane = try await HistoryPane()
  let engine = pane.engine
  #expect(await settle { engine.shown == ["one!?"] })
  engine.beforeAnswer = (.engineStatus, { engine.freeze() })
  pane.press(.undo, times: 2)
  pane.press(.redo)
  #expect(await pane.rests())
  #expect(pane.notice == ClientPolicy.editorCommandUnanswered)

  engine.thaw()
  try await engine.connect()
  #expect(engine.lines == ["one!"])
  #expect(await settle { engine.shown == ["one!"] })
  #expect(pane.notice == nil)
}

/// An undo the engine never got would be done long after the person pressed it, were it sent again.
/// The connection is back while a request that is tried again would still wait for it.
@MainActor @Test func anUndoWithoutAnAnswerIsNotSentAgainOnTheNextConnection() async throws {
  let pane = try await HistoryPane()
  let engine = pane.engine
  engine.beforeAnswer = (.engineStatus, { engine.freeze() })
  pane.press(.undo)
  #expect(await settle { engine.undosSent == 1 })
  #expect(!engine.client.connected)

  engine.thaw()
  try await engine.connect()
  #expect(await pane.rests())
  #expect(engine.undosSent == 1)
  #expect(engine.lines == ["one!"])
}

/// The undo leaves the caret elsewhere than the click that came after it: a key typed for the
/// place of the click has none, and so has one whose file the view left.
@MainActor @Test(arguments: [true, false])
func aKeyWithoutAPlaceBehindAnUndoIsToldAndNotTyped(clicks: Bool) async throws {
  let pane = try await HistoryPane()
  pane.press(.undo)
  if clicks { pane.history.caretWasPlaced() }
  pane.type("x")
  if !clicks { pane.history.follow("file-2", in: pane.engine.client) }
  #expect(await pane.rests())
  #expect(await settle { pane.engine.client.problem == ClientPolicy.editorKeysNotTyped })
  #expect(await settle { pane.engine.lines == ["one!"] })
}
