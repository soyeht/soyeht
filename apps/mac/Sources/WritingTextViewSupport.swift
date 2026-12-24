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
  /// The scroll view a writing text view sits in: the face background and overlay scrollers.
  @MainActor static func writingScrollView(holding textView: NSTextView) -> NSScrollView {
    let scroll = NSScrollView()
    scroll.drawsBackground = true
    scroll.backgroundColor = NSColor(MacTheme.face)
    scroll.hasVerticalScroller = true
    scroll.autohidesScrollers = true
    scroll.scrollerStyle = .overlay
    scroll.borderType = .noBorder
    scroll.documentView = textView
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

extension EngineClient {
  /// Does a command of the text view that goes to an end of the document the page does not reach.
  func does(_ selector: Selector, in file: EditorFileView) -> Bool {
    WritingEndCommand(selector: NSStringFromSelector(selector)).map {
      does($0, in: file.file.fileId)
    } ?? false
  }
}

/// The coordinator of a writing text view. What it does the same way whatever the text looks like
/// is here.
@MainActor protocol WritingTextCoordinator: NSObject, NSTextViewDelegate {
  associatedtype TextView: HostFileTextView
  var textView: TextView { get }
  var text: WritingViewportText { get set }
  var client: EngineClient { get }
  var file: EditorFileView { get }
}

extension WritingTextCoordinator {
  /// Hears from the text view what its delegate is not told.
  func listen() {
    textView.onClick = { [weak self] in self?.text.placed() }
    textView.onCopy = { [weak self] in
      guard let self else { return }
      client.didCopy(textView.selectedRange(), of: text, in: file.file.fileId)
    }
  }

  /// Takes the page the client holds (`WritingViewportText.take`), before it is drawn, with the
  /// selection to draw it with, or nil when the text on screen stays. Nil without a page.
  func takePage() -> (page: FileReadResult, selection: NSRange?)? {
    guard let page = file.viewport else { return nil }
    textView.follow(file)
    let taken = text.take(
      file, selection: textView.selectedRange(), target: client.editorNavigationTarget)
    return (page, taken)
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
