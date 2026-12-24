import Foundation
import SoyehtProtocol

/// What the coordinator of a writing pane asks of its text view.
@MainActor public protocol WritingTextView: AnyObject {
  /// All the text it has, with what is composed.
  var shownText: String { get }
  var shownSelection: NSRange { get set }
  /// Text is composed (a dead key, an input method), which the document does not have yet.
  var hasComposition: Bool { get }
  /// Whether the text is edited, or only read, selected and copied.
  func takeEdits(as file: EditorFileView)
}

/// The coordinator of a writing text view. What it does the same way whatever the text looks like
/// is here: whose place is the caret, which page is drawn, and what is sent when the text view
/// changes its text by itself.
@MainActor public protocol WritingTextCoordinator: AnyObject {
  associatedtype TextView: WritingTextView
  var textView: TextView { get }
  var caret: EditorCaretKeeper { get }
  var text: WritingViewportText { get set }
  var client: EngineClient { get }
  var file: EditorFileView { get }
  /// Puts `replacement` in place of `range` in the document, and draws it. The document may refuse
  /// it: a text view that has it already gets the text of the document back.
  func edit(_ range: NSRange, _ replacement: String)
  /// Draws the document as the client has it now.
  func redraw()
  /// Paints the text view from the active palette.
  func takePalette()
}

extension WritingTextCoordinator {
  public var fileId: String { file.file.fileId }

  // MARK: The caret and the page

  /// The line of the caret, also while that is not on screen.
  public var caretLine: UInt32 {
    caret.away?.line ?? text.line(utf16Offset: textView.shownSelection.location)
  }

  /// The person put the caret where the text view has it. Returns its place in the file. Nil while
  /// text is composed, which the document does not have: the caret keeps the place it had.
  @discardableResult
  public func placeCaret() -> SoyehtProtocol.TextPosition? {
    guard !textView.hasComposition else { return nil }
    return text.place(caret, at: textView.shownSelection)
  }

  /// Takes the page the client holds (`WritingViewportText.take`), before it is drawn: the
  /// selection to draw it with, or nil when the text on screen stays, and where a jump landed.
  /// Nil without a page, and while text is composed, which is not in the page: the end of the
  /// composition draws it.
  public func takePage() -> (page: FileReadResult, selection: NSRange?, landing: NSRange?)? {
    guard let page = file.viewport, !textView.hasComposition else { return nil }
    takePalette()
    textView.takeEdits(as: file)
    let taken = text.take(
      file, selection: textView.shownSelection, target: client.editorNavigationTarget,
      caret: caret, in: client)
    return (page, taken, text.landing() ? taken : nil)
  }

  /// Whether the text view has the text of the document, and no more.
  public var showsDocument: Bool { text.isExactly(textView.shownText) }

  /// The person copied the selection.
  public func copied() { client.didCopy(textView.shownSelection, of: text, in: fileId) }

  // MARK: What is typed

  /// Keeps a key while the caret is not on screen. The text view does not take it then: it is put
  /// into the text here once the caret's page came. Nothing in `replacement` is Backspace.
  public func keeps(_ replacement: String) -> Bool {
    client.keeps(
      { [weak self] in
        guard let self else { return }
        let selection = textView.shownSelection
        let range = replacement.isEmpty ? text.deletion(at: selection) : selection
        if let range, !keeps(replacement) { edit(range, replacement) }
      }, for: caret)
  }

  /// Whether an edit whose place is the caret waits for the page that holds it. It is then done
  /// on the selection of that page.
  public func waits(_ range: NSRange, _ replacement: String) -> Bool {
    range == textView.shownSelection && keeps(replacement)
  }

  /// Makes an edit in the text on screen, and sends it (`EngineClient.type`). Nil when it waits, or
  /// is not made.
  public func type(_ replacement: String, over range: NSRange) -> (edit: TextEdit, cursor: Int)? {
    guard !waits(range, replacement) else { return nil }
    return client.type(replacement, over: range, in: &text, caret: caret, of: fileId)
  }

  // MARK: A text view that changes its text by itself

  /// Whether the text view may make the change it asks about. The document hears of it from
  /// `sendChange`. Each step of a composition may be made.
  public func mayChange(_ range: NSRange, _ replacement: String) -> Bool {
    if textView.hasComposition { return true }
    return !waits(range, replacement)
      && client.mayType(in: text, over: range, caret: caret, of: fileId)
  }

  /// Whether a composition may start at the selection: not while the caret is not on screen, nor
  /// over text that the document would not give up.
  public func mayCompose() -> Bool {
    !client.keeps({}, for: caret)
      && client.mayType(in: text, over: textView.shownSelection, caret: caret, of: fileId)
  }

  /// Sends what the text view has and the document has not, as one edit: a key, a composition that
  /// ended, or a change it made without asking. Nothing while text is composed.
  public func sendChange() {
    let (shown, selection) = (textView.shownText, textView.shownSelection)
    guard !textView.hasComposition,
      let change = text.change(to: shown, caret: NSMaxRange(selection))
    else { return }
    edit(change.range, change.text)
    // A change away from the caret, such as a word that was corrected, leaves it where it was.
    if textView.shownSelection != selection, text.isExactly(shown) {
      textView.shownSelection = selection
    }
  }
}

#if os(macOS)
  import AppKit

  extension HostFileTextView: WritingTextView {
    public var shownText: String { string }
    public var shownSelection: NSRange {
      get { selectedRange() }
      set { setSelectedRange(newValue) }
    }
    public var hasComposition: Bool { isComposing || hasMarkedText() }
  }

  /// Takes every change of a writing text view for the document, which draws it: the text view makes
  /// none itself, but for text that is composed, which it hands over once (`HostFileTextView`).
  @MainActor open class WritingTextDelegate: NSObject, NSTextViewDelegate {
    public override init() { super.init() }

    /// Puts `replacement` in place of `range` in the document.
    open func edit(_ range: NSRange, _ replacement: String) {}

    public func textView(
      _ textView: NSTextView, shouldChangeTextIn range: NSRange, replacementString: String?
    ) -> Bool {
      edit(range, replacementString ?? "")
      return false
    }
  }

  extension WritingTextCoordinator where TextView: HostFileTextView {
    /// Hears from the text view what its delegate is not told.
    public func listen() {
      textView.onClick = { [weak self] in _ = self?.placeCaret() }
      textView.onCompose = { [weak self] in
        guard let self else { return false }
        return client.keeps({}, for: caret)
      }
      textView.onComposed = { [weak self] in Task { self?.redraw() } }
      textView.onCopy = { [weak self] in self?.copied() }
    }

    /// Reads the next page as `pageView` is scrolled.
    public func turnPages(with pager: EditorPager, on pageView: WritingPageView) {
      pager.shown = { [weak self, weak pageView] in
        self.flatMap { pageView?.shown(of: $0.file, as: $0.text) }
      }
    }
  }
#endif
