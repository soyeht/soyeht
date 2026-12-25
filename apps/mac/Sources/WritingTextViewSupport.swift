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
    // Undo is the engine's history of the file (`WritingDocumentTextView`): AppKit's would bring
    // back text the engine does not have.
    allowsUndo = false
    (self as? WritingDocumentTextView)?.nothingToRedo = {
      NotificationCenter.default.post(name: .zoomSoyehtPane, object: nil)
    }
    // A prediction is drawn as composed text, which can end up in the document.
    inlinePredictionType = .no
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

extension WritingTextCoordinator where TextView: HostFileTextView {
  func takePalette() { textView.applyWritingPalette() }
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

extension Collection {
  /// The element at `index`, or nil when the collection has none there.
  subscript(safe index: Index) -> Element? {
    indices.contains(index) ? self[index] : nil
  }
}
