#if os(macOS)
  import AppKit
  import SoyehtProtocol

  /// Takes every change of a writing text view for the document, which draws it: the text view
  /// makes none itself.
  @MainActor open class WritingTextDelegate: NSObject, NSTextViewDelegate {
    public override init() { super.init() }

    /// Puts `replacement` in place of `range` in the document.
    open func edit(_ range: NSRange, _ replacement: String) {}

    public func textView(
      _ textView: NSTextView, shouldChangeTextIn range: NSRange, replacementString: String?
    ) -> Bool {
      // A drop or a corrected word has its place in a text that holds the marked one too, which the
      // document does not have.
      if !textView.hasMarkedText() { edit(range, replacementString ?? "") }
      return false
    }
  }

  /// The coordinator of a writing text view. What it does the same way whatever the text looks like
  /// is here: whose place is the caret, and which page is drawn.
  @MainActor public protocol WritingTextCoordinator: WritingTextDelegate {
    associatedtype TextView: HostFileTextView
    var textView: TextView { get }
    var caret: EditorCaretKeeper { get }
    var text: WritingViewportText { get set }
    var client: EngineClient { get }
    var file: EditorFileView { get }
    /// Draws the document as the client has it now.
    func redraw()
    /// Paints the text view from the active palette.
    func takePalette()
  }

  extension WritingTextCoordinator {
    public var fileId: String { file.file.fileId }

    /// The line of the caret, also while that is not on screen.
    public var caretLine: UInt32 {
      caret.away?.line ?? text.line(utf16Offset: textView.selectedRange().location)
    }

    /// Hears from the text view what its delegate is not told.
    public func listen() {
      textView.onClick = { [weak self] in _ = self?.placeCaret() }
      textView.onCompose = { [weak self] in
        guard let self else { return false }
        // Composed over a hold, it would end as a key that is not taken.
        return client.keeps({}, for: caret) || client.holdsKeyForHistory(text, of: fileId)
      }
      textView.onCommit = { [weak self] in self?.redraw() }
      textView.onComposed = { [weak self] in Task { self?.redraw() } }
      textView.onCopy = { [weak self] in
        guard let self else { return }
        client.didCopy(textView.selectedRange(), of: text, in: fileId)
      }
    }

    /// The person put the caret where the text view has it. Returns its place in the file. Nil
    /// while text is composed, which the document does not have: the caret keeps the place it had.
    @discardableResult
    public func placeCaret() -> SoyehtProtocol.TextPosition? {
      guard !textView.isComposing, !textView.hasMarkedText() else { return nil }
      return text.place(caret, at: textView.selectedRange())
    }

    /// Takes the page the client holds (`WritingViewportText.take`), before it is drawn: the
    /// selection to draw it with, or nil when the text on screen stays, and where a jump landed.
    /// Nil without a page, and while text is composed, which is not in the page: the end of the
    /// composition draws it.
    public func takePage() -> (page: FileReadResult, selection: NSRange?, landing: NSRange?)? {
      guard let page = file.viewport, !textView.hasMarkedText() else { return nil }
      takePalette()
      textView.takeEdits(as: file)
      let taken = text.take(
        file, selection: textView.selectedRange(), target: client.editorNavigationTarget,
        caret: caret, in: client)
      return (page, taken, text.landing() ? taken : nil)
    }

    /// Whether an edit whose place is the caret waits for the page that holds it. It is then done
    /// on the selection of that page.
    public func waits(_ range: NSRange, _ replacement: String) -> Bool {
      guard range == textView.selectedRange() else { return false }
      return client.keeps(
        { [weak self] in if let self { edit(textView.selectedRange(), replacement) } }, for: caret)
    }

    /// Makes an edit in the text on screen, and sends it (`EngineClient.type`). Nil when it waits,
    /// or is not made.
    public func type(_ replacement: String, over range: NSRange) -> (edit: TextEdit, cursor: Int)? {
      guard !waits(range, replacement) else { return nil }
      return client.type(replacement, over: range, in: &text, caret: caret, of: fileId)
    }

    /// Reads the next page as `pageView` is scrolled.
    public func turnPages(with pager: EditorPager, on pageView: WritingPageView) {
      pager.shown = { [weak self, weak pageView] in
        self.flatMap { pageView?.shown(of: $0.file, as: $0.text) }
      }
    }
  }
#endif
