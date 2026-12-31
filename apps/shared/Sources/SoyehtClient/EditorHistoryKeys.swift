import Foundation
import SoyehtProtocol

/// Undo and redo as the person presses them, and the keys typed behind one that is not done yet
/// (contract 09, items 9a and 14a).
///
/// The engine keeps the history, so an undo is done once the engine answered and its page is on
/// screen. Presses are done in their order, one at a time. A key pressed meanwhile waits and is
/// done where the undo leaves the caret, never on text the engine is replacing. When one of them
/// cannot be done, none that waits behind it is: each was pressed for what the person expected to
/// see after it, and none may change the text later. The keys are done then.
@MainActor public final class EditorHistoryKeys {
  /// A key done on the selections the text view has when it is done. False: the view is gone.
  public typealias Key = @MainActor () -> Bool

  private enum Step {
    case replay(EditorHistoryDirection, nothingToDo: @MainActor () -> Void)
    case key(Key)

    var isKey: Bool { if case .key = self { true } else { false } }
  }

  private var waiting: [Step] = []
  /// An undo or a redo was sent and its text is not on screen yet.
  private var replaying = false
  /// The page of the one that is done, and the jump to its caret, until the view has drawn them.
  private var awaited: (page: UInt64, target: String?)?
  private var drawn: (page: UInt64, target: String?) = (0, nil)
  /// A key that waited is being done: it is not to wait again.
  private var doingKey = false
  /// The person put the caret elsewhere, which is not where the undo leaves it.
  private var caretPlaced = false
  private var keysLost = false
  private weak var client: EngineClient?
  private var fileId = ""
  private var run: UInt64 = 0

  public init() {}

  /// Whether a press waits, or the text of one is not on screen.
  var isBusy: Bool { !doingKey && (replaying || !waiting.isEmpty) }

  /// Whether a key waits: what is pressed after it is done after it.
  public var holdsKeys: Bool { waiting.contains(where: \.isKey) }

  /// Starts anew for another file: what waited was for the text of the old one.
  public func follow(_ fileId: String, in client: EngineClient) {
    self.client = client
    guard self.fileId != fileId else { return }
    self.fileId = fileId
    run &+= 1
    if holdsKeys { keysLost = true }
    (waiting, replaying, awaited, drawn) = ([], false, nil, (0, nil))
    rest()
  }

  /// `isRepeat` says that the key is held down. `nothingToDo` runs when the history has no such
  /// step.
  public func replay(
    _ direction: EditorHistoryDirection, isRepeat: Bool = false,
    nothingToDo: @escaping @MainActor () -> Void = {}
  ) {
    guard isBusy else { return start(direction, nothingToDo) }
    if !isRepeat { waiting.append(.replay(direction, nothingToDo: nothingToDo)) }
  }

  /// Takes a key pressed behind an undo that is not done. False: the key is to be done now.
  /// `atCaret` is false for text that has a place of its own, as one that is dropped: that place
  /// is of the text the undo replaces.
  public func holds(atCaret: Bool = true, _ key: @escaping Key) -> Bool {
    guard isBusy else { return false }
    if atCaret, !caretPlaced { waiting.append(.key(key)) } else { keysLost = true }
    return true
  }

  /// The person put the caret in the text on screen.
  public func caretWasPlaced() { if isBusy { caretPlaced = true } }

  /// The view shows the page `page` (`EditorFileView.pageRead`) and has seen the jump `target`.
  public func drew(page: UInt64, target: String?) {
    drawn = (page, target)
    settle()
  }

  private func start(
    _ direction: EditorHistoryDirection, _ nothingToDo: @escaping @MainActor () -> Void
  ) {
    guard let client else { return }
    replaying = true
    Task { [fileId, run] in
      var applied: FileUndoResult?
      do {
        let result = try await client.replayEditorHistory(fileId, direction: direction)
        if result.applied { applied = result } else { nothingToDo() }
      } catch {
        // The pane says what became of the command. A connection that ended before the page of the
        // undo was read is the same to the person as no answer.
        if (error as? ClientFailure)?.canRetry == true {
          if client.editorFiles[fileId]?.commandNotice == nil {
            client.noteEditorCommand(fileId, ClientPolicy.editorCommandUnanswered)
          }
          client.reportEditorFailure(error, fileId: fileId)
        } else {
          client.tell(error)
        }
        if run == self.run { waiting.removeAll { !$0.isKey } }
      }
      guard run == self.run else { return }
      guard let applied else { return end() }
      let target = applied.cursor == nil ? nil : client.editorNavigationTarget?.id
      awaited = (client.editorFiles[fileId]?.pageRead ?? 0, target)
      settle()
    }
  }

  /// Goes on once the text of the undo is on screen, after the render that put it there: that must
  /// end before its text is edited. A jump that another one replaced is not waited for.
  private func settle() {
    guard let awaited, drawn.page >= awaited.page,
      awaited.target == nil || drawn.target == awaited.target
        || client?.editorNavigationTarget?.id != awaited.target
    else { return }
    self.awaited = nil
    Task { [run] in if run == self.run { end() } }
  }

  private func end() {
    replaying = false
    while !replaying, !waiting.isEmpty {
      switch waiting.removeFirst() {
      case .replay(let direction, let nothingToDo): start(direction, nothingToDo)
      case .key(let key):
        doingKey = true
        if !key() { keysLost = true }
        doingKey = false
      }
    }
    if !replaying { rest() }
  }

  private func rest() {
    caretPlaced = false
    guard keysLost else { return }
    keysLost = false
    // Not from inside the render that may have brought another file.
    Task { [client] in client?.tell(ClientFailure.editorCommand(ClientPolicy.editorKeysNotTyped)) }
  }
}
