import Foundation
import SoyehtProtocol

#if os(macOS)
  import AppKit
#endif

// Undo and Redo of a writing pane (contract 09, item 9f): the engine's history of the file, the
// one the code pane replays. The text views have no undo of their own, which would show text the
// engine does not have.

/// Why a writing pane takes no key for a moment after Undo or Redo.
enum WritingHistoryHold: Equatable {
  /// The engine was asked and has not answered.
  case asked
  /// The engine changed the text and the pane does not show a page of that revision yet: a key
  /// would go to a place of the text that is gone.
  case awaitsPage(UInt64)
}

extension EngineClient {
  /// Undoes or redoes in the file of a writing pane, as `replayEditorHistory` does, and tells the
  /// person when it cannot. The caret then lands where the change was (`WritingViewportText.take`).
  /// `nothingToReplay` runs when the engine's history has no such step. Nil when nothing was
  /// asked: an Undo or a Redo is on its way, or there is no connection.
  @discardableResult
  public func replayWritingHistory(
    _ fileId: String, _ direction: EditorHistoryDirection,
    nothingToReplay: (@MainActor () -> Void)? = nil
  ) -> Task<Void, Never>? {
    guard writingHistoryHolds[fileId] != .asked, editorFiles[fileId] != nil else { return nil }
    // A request would wait for a connection, and change the text when nobody expects it.
    guard connected else {
      tell(ClientFailure.disconnected)
      return nil
    }
    writingHistoryHolds[fileId] = .asked
    return Task {
      if await replayHeldWritingHistory(fileId, direction) == false { nothingToReplay?() }
    }
  }

  /// Whether the engine changed the text; nil when it was not asked or did not say.
  private func replayHeldWritingHistory(
    _ fileId: String, _ direction: EditorHistoryDirection
  ) async -> Bool? {
    let discards = editorFiles[fileId]?.textDiscards
    sendAgainWhatWasUnanswered(fileId)
    await settleEditorWrites(fileId)
    // The engine refused what was typed while it was on its way, and the person was told. An
    // Undo now would take back the words before it, which are still on screen.
    guard editorFiles[fileId]?.textDiscards == discards else {
      writingHistoryHolds[fileId] = nil
      return nil
    }
    let before = editorFiles[fileId]?.file.revision
    var applied: Bool?
    do {
      applied = try await replayEditorHistory(fileId, direction: direction).applied
    } catch {
      tell(error)
    }
    let view = editorFiles[fileId]
    writingHistoryHolds[fileId] =
      view?.file.revision == before
      ? nil : view.flatMap { UInt64($0.file.revision) }.map(WritingHistoryHold.awaitsPage)
    // The request put off the reload that the last key was owed, or the new page did not come.
    if view?.viewport?.file.revision != view?.file.revision { scheduleEditorReload(fileId) }
    return applied
  }

  /// Whether a key of a writing pane that shows `text` is not taken: an Undo or a Redo is on its
  /// way, or what it left is not on screen yet.
  func holdsKeyForHistory(_ text: WritingViewportText, of fileId: String) -> Bool {
    guard let hold = writingHistoryHolds[fileId], let view = editorFiles[fileId] else {
      return false
    }
    if case .awaitsPage(let revision) = hold, text.revision >= revision {
      writingHistoryHolds[fileId] = nil
      return false
    }
    if !connected {
      tell(ClientFailure.disconnected)
    } else if hold != .asked, editorRefreshTasks[fileId] == nil,
      view.viewport?.file.revision != view.file.revision
    {
      scheduleEditorReload(fileId)
    }
    return true
  }
}

/// The undo manager of a writing text view of UIKit. Every way the system has to ask for an Undo
/// (a keyboard, the menu bar, a shake, a gesture) asks it, and it asks the engine. Nothing is
/// ever recorded in it.
public final class WritingHistoryUndoManager: UndoManager {
  private let replay: @MainActor (EditorHistoryDirection) -> Void

  public init(replay: @escaping @MainActor (EditorHistoryDirection) -> Void) {
    self.replay = replay
    super.init()
    disableUndoRegistration()
  }

  public override var canUndo: Bool { true }
  public override var canRedo: Bool { true }
  public override func undo() { replay(.undo) }
  public override func redo() { replay(.redo) }
}

#if os(macOS)
  /// The text view of a writing document: Command-Z, Shift-Command-Z and the Edit menu's Undo and
  /// Redo replay the engine's history of the file. The menu never dims them, as in the code pane.
  @MainActor open class WritingDocumentTextView: HostFileTextView {
    /// What Shift-Command-Z does when there is nothing to redo: elsewhere it zooms the pane
    /// (ADR 0184).
    public var nothingToRedo: (@MainActor () -> Void)?

    @objc public func undo(_ sender: Any?) { replay(.undo) }

    @objc public func redo(_ sender: Any?) { replay(.redo) }

    open override func validateUserInterfaceItem(
      _ item: NSValidatedUserInterfaceItem
    ) -> Bool {
      switch item.action {
      case #selector(undo(_:)), #selector(redo(_:)): documentFileId != nil
      default: super.validateUserInterfaceItem(item)
      }
    }

    open override func performKeyEquivalent(with event: NSEvent) -> Bool {
      let flags = event.modifierFlags.intersection(.deviceIndependentFlagsMask)
      guard window?.firstResponder === self,
        flags.intersection([.command, .control, .option]) == .command,
        event.charactersIgnoringModifiers?.lowercased() == "z"
      else { return super.performKeyEquivalent(with: event) }
      if flags.contains(.shift) {
        replay(.redo, nothingToReplay: nothingToRedo)
      } else {
        replay(.undo)
      }
      return true
    }

    private func replay(
      _ direction: EditorHistoryDirection,
      nothingToReplay: (@MainActor () -> Void)? = nil
    ) {
      guard let documentFileId else { return }
      documentEngine?.replayWritingHistory(
        documentFileId, direction, nothingToReplay: nothingToReplay)
    }
  }
#endif
