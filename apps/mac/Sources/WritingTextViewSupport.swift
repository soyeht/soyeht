import AppKit
import SoyehtClient
import SoyehtProtocol
import SwiftUI

/// What a writing text viewport's coordinator does for its scroll view.
@MainActor protocol WritingViewportCoordinator: NSObject {
  associatedtype Parent
  init(_ parent: Parent)
  var parent: Parent { get set }
  func makeScrollView() -> NSScrollView
  func update(_ scrollView: NSScrollView)
}

/// A writing text viewport: a scroll view of text that its coordinator keeps in step with the
/// document, and that tells the coordinator when it scrolls.
protocol WritingScrollViewport: NSViewRepresentable
where
  NSViewType == NSScrollView, Coordinator: WritingViewportCoordinator, Coordinator.Parent == Self
{}

extension WritingScrollViewport {
  func makeCoordinator() -> Coordinator { Coordinator(self) }

  func makeNSView(context: Context) -> NSScrollView { context.coordinator.makeScrollView() }

  func updateNSView(_ scrollView: NSScrollView, context: Context) {
    context.coordinator.parent = self
    context.coordinator.update(scrollView)
  }

  static func dismantleNSView(_ scrollView: NSScrollView, coordinator: Coordinator) {
    NotificationCenter.default.removeObserver(
      coordinator, name: NSView.boundsDidChangeNotification, object: scrollView.contentView)
  }
}

extension NSScrollView {
  /// The scroll view a writing text sits in: the face background and overlay scrollers.
  @MainActor static func writingScrollView() -> NSScrollView {
    let scroll = NSScrollView()
    scroll.drawsBackground = true
    scroll.backgroundColor = NSColor(MacTheme.face)
    scroll.hasVerticalScroller = true
    scroll.autohidesScrollers = true
    scroll.scrollerStyle = .overlay
    scroll.borderType = .noBorder
    return scroll
  }
}

extension NSTextView {
  /// Paints the view and its scroll view from the active palette.
  @MainActor func applyWritingPalette() {
    enclosingScrollView?.backgroundColor = NSColor(MacTheme.face)
    backgroundColor = NSColor(MacTheme.face)
    insertionPointColor = NSColor(MacTheme.accent)
    selectedTextAttributes = [.backgroundColor: NSColor(MacTheme.selection)]
  }

  /// Moves the caret to a UTF-16 offset and scrolls it into view.
  @MainActor func placeCaret(at location: Int) {
    setSelectedRange(NSRange(location: location, length: 0))
    scrollRangeToVisible(NSRange(location: location, length: 0))
  }

  /// The editing behavior every writing text view shares.
  @MainActor func configureWritingEditing(
    delegate: NSTextViewDelegate, checksSpelling: Bool = true
  ) {
    self.delegate = delegate
    isRichText = false
    importsGraphics = false
    allowsUndo = true
    usesFindPanel = true
    if checksSpelling { isContinuousSpellCheckingEnabled = true }
    drawsBackground = true
    applyWritingPalette()
  }

  /// Scrolls to where a jump put the caret, after the update that drew its page: the view tells
  /// its delegate then, which may change what SwiftUI is drawing now.
  @MainActor func showLanding(_ range: NSRange) {
    Task { [weak self] in
      guard let self, NSMaxRange(range) <= (string as NSString).length else { return }
      placeCaret(at: range.location)
    }
  }

  /// Lays the text out as one column that follows the width of the view.
  @MainActor func configureWritingColumn(inset: NSSize) {
    textContainerInset = inset
    minSize = NSSize(width: 0, height: 0)
    maxSize = NSSize(
      width: CGFloat.greatestFiniteMagnitude, height: CGFloat.greatestFiniteMagnitude)
    isVerticallyResizable = true
    isHorizontallyResizable = false
    autoresizingMask = [.width]
    textContainer?.widthTracksTextView = true
    textContainer?.lineFragmentPadding = 0
  }
}

/// Takes every change of a writing text view for the document, which draws it: the text view makes
/// none itself.
@MainActor class WritingTextDelegate: NSObject, NSTextViewDelegate {
  /// Puts `replacement` in place of `range` in the document.
  func edit(_ range: NSRange, _ replacement: String) {}

  func textView(
    _ textView: NSTextView, shouldChangeTextIn range: NSRange, replacementString: String?
  ) -> Bool {
    edit(range, replacementString ?? "")
    return false
  }
}

/// The coordinator of a writing text view. What it does the same way whatever the text looks like
/// is here: whose place is the caret, and which page is drawn.
@MainActor protocol WritingTextCoordinator: WritingTextDelegate {
  associatedtype TextView: HostFileTextView
  var textView: TextView { get }
  var caret: EditorCaretKeeper { get }
  var text: WritingViewportText { get set }
  var client: EngineClient { get }
  var file: EditorFileView { get }
  /// Draws the document as the client has it now.
  func redraw()
}

extension WritingTextCoordinator {
  var fileId: String { file.file.fileId }

  /// The line of the caret, also while that is not on screen.
  var caretLine: UInt32 {
    caret.away?.line ?? text.line(utf16Offset: textView.selectedRange().location)
  }

  /// Hears from the text view what its delegate is not told.
  func listen() {
    textView.onClick = { [weak self] in _ = self?.placeCaret() }
    textView.onCompose = { [weak self] in
      guard let self else { return false }
      return client.keeps({}, for: caret)
    }
    textView.onComposed = { [weak self] in Task { self?.redraw() } }
    textView.onCopy = { [weak self] in
      guard let self else { return }
      client.didCopy(textView.selectedRange(), of: text, in: fileId)
    }
  }

  /// The person put the caret where the text view has it. Returns its place in the file.
  @discardableResult
  func placeCaret() -> SoyehtProtocol.TextPosition? {
    text.place(caret, at: textView.selectedRange())
  }

  /// Takes the page the client holds (`WritingViewportText.take`), before it is drawn: the
  /// selection to draw it with, or nil when the text on screen stays, and where a jump landed.
  /// Nil without a page, and while text is composed, which is not in the page: the end of the
  /// composition draws it.
  func takePage() -> (page: FileReadResult, selection: NSRange?, landing: NSRange?)? {
    guard let page = file.viewport, !textView.hasMarkedText() else { return nil }
    textView.follow(file)
    let taken = text.take(
      file, selection: textView.selectedRange(), target: client.editorNavigationTarget,
      caret: caret, in: client)
    return (page, taken, text.landing() ? taken : nil)
  }

  /// Whether an edit whose place is the caret waits for the page that holds it. It is then done
  /// on the selection of that page.
  func waits(_ range: NSRange, _ replacement: String) -> Bool {
    guard range == textView.selectedRange() else { return false }
    return client.keeps(
      { [weak self] in if let self { edit(textView.selectedRange(), replacement) } }, for: caret)
  }

  /// Makes an edit in the text on screen, and sends it (`EngineClient.type`). Nil when it waits, or
  /// is not made.
  func type(_ replacement: String, over range: NSRange) -> (edit: TextEdit, cursor: Int)? {
    guard !waits(range, replacement) else { return nil }
    return client.type(replacement, over: range, in: &text, caret: caret, of: fileId)
  }

  /// Reads the next page as `pageView` is scrolled.
  func turnPages(with pager: EditorPager, on pageView: WritingPageView) {
    pager.shown = { [weak self, weak pageView] in
      self.flatMap { pageView?.shown(of: $0.file, as: $0.text) }
    }
  }
}

extension WritingTextCoordinator where TextView == WritingImagePasteTextView {
  /// Puts a pasted or dropped image in the document, at the selection.
  func acceptImages() {
    textView.acceptImages(for: client) { [weak self] pasteboard in
      guard let self else { return false }
      return WritingImageInsertion.insert(
        from: pasteboard, caret: caret, client: client, fileId: fileId
      ) { [weak self] in self.flatMap { $0.text.wireRange($0.textView.selectedRange()) } }
    }
  }
}

extension EngineClient {
  /// Takes a command from the text view when the page on screen is not the one it is for: it goes
  /// to an end of the document the page does not reach, or its place is the caret and that is not
  /// on screen. Moves, deletions and line breaks all come through here.
  func does(
    _ selector: Selector, of textView: NSTextView, caret: EditorCaretKeeper, in file: EditorFileView
  ) -> Bool {
    let command = NSStringFromSelector(selector)
    if EditorCaretKeeper.startsFromCaret(command), !caret.movesOnPage(command),
      keeps({ [weak textView] in textView?.doCommand(by: selector) }, for: caret)
    {
      return true
    }
    return WritingEndCommand(selector: command).map { does($0, in: file.file.fileId) } ?? false
  }
}

extension HostFileTextView {
  /// What every update takes: the palette, and whether the file takes edits.
  func follow(_ file: EditorFileView) {
    applyWritingPalette()
    takeEdits(as: file)
  }
}

extension Collection {
  /// The element at `index`, or nil when the collection has none there.
  subscript(safe index: Index) -> Element? {
    indices.contains(index) ? self[index] : nil
  }
}
