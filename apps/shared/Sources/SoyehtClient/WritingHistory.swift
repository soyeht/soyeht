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

    @objc func undo(_ sender: Any?) { replay(.undo) }

    @objc func redo(_ sender: Any?) { replay(.redo) }

    open override func validateUserInterfaceItem(
      _ item: NSValidatedUserInterfaceItem
    ) -> Bool {
      switch item.action {
      case #selector(undo(_:)), #selector(redo(_:)): takesKeys && documentFileId != nil
      default: super.validateUserInterfaceItem(item)
      }
    }

    open override func performKeyEquivalent(with event: NSEvent) -> Bool {
      let flags = event.modifierFlags.intersection(.deviceIndependentFlagsMask)
      guard window?.firstResponder === self, !hasMarkedText(),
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
      // Behind another tab the text does not change. What is composed is not in the document yet,
      // and an Undo would move where it goes.
      guard takesKeys, !hasMarkedText(), let documentFileId else { return }
      documentEngine?.replayWritingHistory(
        documentFileId, direction, nothingToReplay: nothingToReplay)
    }
  }
#endif
