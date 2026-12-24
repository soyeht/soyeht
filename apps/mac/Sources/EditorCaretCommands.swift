import AppKit
import SoyehtClient
import SoyehtProtocol

/// The keys of the code editor whose place is the caret, when the page on screen does not hold
/// the caret (`EditorCaretKeeper`): they wait, the caret's page is read, and they are done there.
extension EditorNativeViewport.Coordinator {
  var selectedRanges: [NSRange] { textView.selectedRanges.map(\.rangeValue) }

  /// Where the text view has its caret, which is the person's unless that one is away.
  func caretPosition() -> TextPosition? { position(at: textView.selectedRange().location) }

  /// The person or a jump put the caret in the text on screen.
  func caretWasPlaced() { caret.placed(on: caretPosition()?.line) }

  /// Keeps a key for the caret when that is not on screen, and brings the caret there. `ranges`
  /// says where the key goes: only the text view's own selection stands for the caret.
  func waits(
    _ ranges: [NSRange],
    _ key: @escaping @MainActor (EditorNativeViewport.Coordinator, [NSRange]) -> Void
  ) -> Bool {
    guard ranges == selectedRanges else { return false }
    let (client, fileId) = (parent.client, parent.view.file.fileId)
    return caret.holds { [weak self] in
      if let self { key(self, selectedRanges) }
    } bring: { place in
      do {
        try await client.goToEditorLine(fileId, line: place.line, column: place.column)
        return true
      } catch {
        client.problem = error.localizedDescription
        return false
      }
    }
  }

  /// Asks for the caret's page when it is not on screen, without a key to do there.
  func bringsCaretBack() -> Bool { waits(selectedRanges) { _, _ in } }

  /// Moves, deletions and line breaks all come through here before the text view does them.
  func textView(_ textView: NSTextView, doCommandBy selector: Selector) -> Bool {
    guard !replayingHistory,
      EditorCaretKeeper.startsFromCaret(NSStringFromSelector(selector))
    else { return false }
    return waits(selectedRanges) { coordinator, _ in coordinator.textView.doCommand(by: selector) }
  }
}
