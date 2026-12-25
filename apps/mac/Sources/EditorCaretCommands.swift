import AppKit
import SoyehtClient
import SoyehtProtocol

/// The keys of the code editor whose place is the caret, when the page on screen does not hold
/// the caret (`EditorCaretKeeper`): they wait, the caret's page is read, and they are done there.
extension EditorNativeViewport.Coordinator {
  var selectedRanges: [NSRange] { textView.selectedRanges.map(\.rangeValue) }

  /// Where the text view has its caret, which is the person's unless that one is away.
  func caretPosition() -> TextPosition? { position(at: textView.selectedRange().location) }

  /// The person put the caret in the text on screen.
  func caretWasPlaced() {
    history.caretWasPlaced()
    caret.placed(on: caretPosition()?.line)
  }

  func replayHistory(_ direction: EditorHistoryDirection, zoomWhenNothingToRedo: Bool = false) {
    let event = NSApp.currentEvent
    let isRepeat = event?.type == .keyDown && event?.isARepeat == true
    history.replay(direction, isRepeat: isRepeat) {
      if zoomWhenNothingToRedo {
        NotificationCenter.default.post(name: .zoomSoyehtPane, object: nil)
      }
    }
  }

  /// Keeps a key for the text an undo leaves, or for the caret when that is not on screen, and
  /// brings the caret there. `ranges` says where the key goes: only the text view's own selection
  /// stands for the caret.
  func waits(
    _ ranges: [NSRange],
    _ key: @escaping @MainActor (EditorNativeViewport.Coordinator, [NSRange]) -> Void
  ) -> Bool {
    let atCaret = ranges == selectedRanges
    let press: EditorHistoryKeys.Key = { [weak self] in
      guard let self else { return false }
      key(self, selectedRanges)
      return true
    }
    if history.holds(atCaret: atCaret, press) { return true }
    return atCaret && caret.holds { _ = press() }
  }

  /// Asks for the caret's page when it is not on screen, without a key to do there.
  func bringsCaretBack() -> Bool { waits(selectedRanges) { _, _ in } }

  /// Moves, deletions and line breaks all come through here before the text view does them.
  func textView(_ textView: NSTextView, doCommandBy selector: Selector) -> Bool {
    let command = NSStringFromSelector(selector)
    guard EditorCaretKeeper.startsFromCaret(command), !caret.movesOnPage(command) else {
      return false
    }
    return waits(selectedRanges) { coordinator, _ in coordinator.textView.doCommand(by: selector) }
  }
}
