import SoyehtClient
import SoyehtProtocol
import SwiftUI
import UIKit

@MainActor
struct PhoneWritingTextEditor: UIViewRepresentable {
  @Bindable var client: EngineClient
  let view: EditorFileView
  let document: WritingDocument
  let accessibilityName: String
  let onEditingActivity: () -> Void
  let onSelectionActivity: (Bool) -> Void
  let onScrollActivity: () -> Void
  let onFormat: (WritingFormatKind, SoyehtProtocol.TextRange, String) -> Void
  let onDestination: (WritingFormatKind, SoyehtProtocol.TextRange, String) -> Void

  func makeCoordinator() -> Coordinator { Coordinator(self) }

  func makeUIView(context: Context) -> UITextView {
    context.coordinator.makeTextView()
  }

  func updateUIView(_ textView: UITextView, context: Context) {
    context.coordinator.parent = self
    context.coordinator.redraw()
  }

  @MainActor final class Coordinator: NSObject, UITextViewDelegate, WritingChangeCoordinator {
    var parent: PhoneWritingTextEditor
    var client: EngineClient { parent.client }
    var file: EditorFileView { parent.view }
    let textView = PhoneWritingTextView()
    let caret = EditorCaretKeeper()
    var text = WritingViewportText()
    private var rendering = false
    private var renderedFont: WritingFont?
    private var renderedTheme: TerminalColorTheme?
    private var renderedFocusMode: Bool?
    private var renderedActiveLine: UInt32?

    init(_ parent: PhoneWritingTextEditor) {
      self.parent = parent
    }

    func makeTextView() -> UITextView {
      textView.delegate = self
      listen()
      textView.isEditable = true
      textView.isSelectable = true
      textView.isScrollEnabled = true
      textView.alwaysBounceVertical = true
      textView.backgroundColor = UIColor(PhonePalette.face)
      textView.textContainerInset = .zero
      textView.textContainer.lineFragmentPadding = 0
      textView.keyboardDismissMode = .interactive
      textView.autocorrectionType = .yes
      textView.spellCheckingType = .yes
      textView.indicatorStyle = .default
      return textView
    }

    func redraw() {
      guard let (_, taken, landing) = takePage() else { return }
      let theme = SoyehtThemeStore.shared.activeTheme
      // This pane does not page as it is scrolled, so it shows the page of the caret.
      if taken != nil { caret.bringBack() }
      let needsStyle = renderedFont != parent.document.font || renderedTheme != theme
      let needsFocus =
        renderedFocusMode != parent.document.focusMode
        || (parent.document.focusMode && renderedActiveLine != caretLine)
      if taken != nil || needsStyle {
        render(selection: taken ?? textView.selectedRange)
        textView.accessibilityLabel = "\(parent.accessibilityName), text document"
        renderedFont = parent.document.font
        renderedTheme = theme
      } else if needsFocus {
        applyFocusAttributes()
      }
      if landing != nil { textView.showLanding() }
    }

    func render(selection: NSRange) {
      let clamped = text.clamped(selection)
      let activeLine = text.line(utf16Offset: clamped.location)
      let attributed = NSMutableAttributedString(string: text.source, attributes: attributes())
      if parent.document.focusMode {
        let dimmed = UIColor(PhonePalette.ink).withAlphaComponent(
          CGFloat(WritingChromeMetrics.standard.dimmedOpacity))
        for range in text.inactiveLineRanges(activeLine: activeLine) {
          attributed.addAttribute(.foregroundColor, value: dimmed, range: range)
        }
      }
      rendering = true
      textView.attributedText = attributed
      textView.selectedRange = clamped
      textView.typingAttributes = attributes()
      rendering = false
      renderedFocusMode = parent.document.focusMode
      renderedActiveLine = activeLine
    }

    private func applyFocusAttributes() {
      guard !textView.hasComposition, showsDocument else { return }
      let length = textView.textStorage.length
      let activeLine = caretLine
      guard length > 0 else {
        renderedFocusMode = parent.document.focusMode
        renderedActiveLine = activeLine
        return
      }
      let ink = UIColor(PhonePalette.ink)
      let dimmed = ink.withAlphaComponent(CGFloat(WritingChromeMetrics.standard.dimmedOpacity))
      let savedSelection = textView.selectedRange
      let savedOffset = textView.contentOffset
      rendering = true
      textView.textStorage.beginEditing()
      textView.textStorage.addAttribute(
        .foregroundColor, value: ink, range: NSRange(location: 0, length: length))
      if parent.document.focusMode {
        for range in text.inactiveLineRanges(activeLine: activeLine)
        where NSMaxRange(range) <= length {
          textView.textStorage.addAttribute(.foregroundColor, value: dimmed, range: range)
        }
      }
      textView.textStorage.endEditing()
      if textView.selectedRange != savedSelection {
        textView.selectedRange = text.clamped(savedSelection)
      }
      if textView.contentOffset != savedOffset {
        textView.contentOffset = savedOffset
      }
      textView.typingAttributes = attributes()
      rendering = false
      renderedFocusMode = parent.document.focusMode
      renderedActiveLine = activeLine
    }

    func edit(_ range: NSRange, _ replacement: String) {
      guard let change = type(replacement, over: range) else { return }
      parent.onEditingActivity()
      // The text view has what it changed itself.
      if showsDocument {
        if parent.document.focusMode, renderedActiveLine != caretLine {
          applyFocusAttributes()
        }
        return
      }
      render(selection: NSRange(location: change.cursor, length: 0))
      textView.scrollRangeToVisible(textView.selectedRange)
    }

    func textView(
      _ textView: UITextView, shouldChangeTextIn range: NSRange,
      replacementText: String
    ) -> Bool {
      mayChange(range, replacementText)
    }

    func textViewDidChange(_ textView: UITextView) {
      if !rendering { sendChange() }
    }

    func textViewDidEndEditing(_ textView: UITextView) { endEditing() }

    func textViewDidChangeSelection(_ textView: UITextView) {
      if !rendering {
        placeCaret()
        if parent.document.focusMode, renderedActiveLine != caretLine {
          applyFocusAttributes()
        }
      }
      parent.onSelectionActivity(textView.selectedRange.length > 0)
    }

    func scrollViewWillBeginDragging(_ scrollView: UIScrollView) {
      parent.onScrollActivity()
    }

    func textView(
      _ textView: UITextView, editMenuForTextIn range: NSRange,
      suggestedActions: [UIMenuElement]
    ) -> UIMenu? {
      guard range.length > 0, let wireRange = text.wireRange(range) else {
        return UIMenu(children: suggestedActions)
      }
      let selectedText = (text.source as NSString).substring(with: text.clamped(range))
      let actions = PhoneWritingMetrics.chromePolicy.plan(
        kind: .text, hasSelection: true
      ).selectionActions
      let format = UIMenu(
        title: "Format", options: .displayInline,
        children: actions.compactMap {
          menuElement(for: $0, range: wireRange, selectedText: selectedText)
        })
      return UIMenu(children: suggestedActions + [format])
    }

    private func menuElement(
      for chromeAction: WritingChromeAction, range: SoyehtProtocol.TextRange,
      selectedText: String
    ) -> UIMenuElement? {
      let title = chromeAction.title()
      if let kind = chromeAction.directFormat {
        return action(
          title, image: chromeAction.systemImage, kind: kind, range: range,
          selectedText: selectedText)
      }
      if let kind = chromeAction.destinationFormat {
        return destinationAction(
          title, image: chromeAction.systemImage, kind: kind, range: range,
          selectedText: selectedText)
      }
      guard !chromeAction.formatChoices.isEmpty else { return nil }
      return UIMenu(
        title: title, image: UIImage(systemName: chromeAction.systemImage),
        children: chromeAction.formatChoices.map {
          action($0.title, kind: $0.kind, range: range, selectedText: selectedText)
        })
    }

    private func action(
      _ title: String, image: String? = nil, kind: WritingFormatKind,
      range: SoyehtProtocol.TextRange, selectedText: String
    ) -> UIAction {
      UIAction(title: title, image: image.flatMap(UIImage.init(systemName:))) { [weak self] _ in
        guard let self else { return }
        Task { @MainActor in self.parent.onFormat(kind, range, selectedText) }
      }
    }

    private func destinationAction(
      _ title: String, image: String, kind: WritingFormatKind,
      range: SoyehtProtocol.TextRange, selectedText: String
    ) -> UIAction {
      UIAction(title: title, image: UIImage(systemName: image)) { [weak self] _ in
        guard let self else { return }
        Task { @MainActor in self.parent.onDestination(kind, range, selectedText) }
      }
    }

    private func attributes() -> [NSAttributedString.Key: Any] {
      let paragraph = NSMutableParagraphStyle()
      paragraph.minimumLineHeight = PaneLayoutContentMetrics.textLineHeight
      paragraph.maximumLineHeight = PaneLayoutContentMetrics.textLineHeight
      return [
        .font: PhoneWritingMetrics.uiFont(for: parent.document.font),
        .foregroundColor: UIColor(PhonePalette.ink),
        .paragraphStyle: paragraph,
      ]
    }
  }
}

/// The text view of a writing document. UIKit goes to the ends of the text it has with a
/// keyboard's Command and arrow keys; here they are the ends of the document. Its Undo and Redo
/// are the engine's history of the file (`WritingHistoryUndoManager`), not UIKit's.
@MainActor final class PhoneWritingTextView: UITextView {
  /// Does the command when the page does not reach that end, and says whether it did.
  var onEndCommand: ((WritingEndCommand) -> Bool)?
  /// Runs after the selection was copied.
  var onCopy: (() -> Void)?
  /// Runs before text is composed (a dead key, an input method). False: it is not.
  var onCompose: (() -> Bool)?
  /// Runs when the composition is over, however it ended.
  var onComposed: (() -> Void)?
  /// Undo or Redo was asked for, by any of the ways UIKit has.
  var onHistory: ((EditorHistoryDirection) -> Void)?
  private lazy var history: WritingHistoryUndoManager = .init { [weak self] in
    self?.onHistory?($0)
  }

  override var undoManager: UndoManager? { history }

  /// Keeps a Backspace while the caret is not on screen, and says whether it did: at the start of
  /// the text, where the text view then has its own, UIKit tells the delegate of none.
  var onDelete: (() -> Bool)?
  /// A call that starts, changes or ends a composition is being made. What UIKit asks and tells
  /// the delegate meanwhile is a step of it.
  private(set) var isComposing = false

  override func setMarkedText(_ markedText: String?, selectedRange: NSRange) {
    mark(markedText) { super.setMarkedText(markedText, selectedRange: selectedRange) }
  }

  override func setAttributedMarkedText(_ markedText: NSAttributedString?, selectedRange: NSRange) {
    // UIKit sees this one and calls it, whether or not its own text view has it: a text input
    // need not.
    let method = #selector(UITextInput.setAttributedMarkedText(_:selectedRange:))
    guard UITextView.instancesRespond(to: method) else {
      return setMarkedText(markedText?.string, selectedRange: selectedRange)
    }
    mark(markedText?.string) {
      super.setAttributedMarkedText(markedText, selectedRange: selectedRange)
    }
  }

  private func mark(_ text: String?, _ change: () -> Void) {
    let starts = markedTextRange == nil && text?.isEmpty == false
    if !starts || onCompose?() != false { compose(starts, change) }
  }

  override func unmarkText() { compose { super.unmarkText() } }

  override func insertText(_ text: String) { compose { super.insertText(text) } }

  private func compose(_ starts: Bool = false, _ change: () -> Void) {
    let isStep = isComposing
    let composes = starts || markedTextRange != nil
    isComposing = isStep || composes
    change()
    isComposing = isStep
    if !isStep, composes, markedTextRange == nil { onComposed?() }
  }

  override func deleteBackward() {
    if onDelete?() != true { compose { super.deleteBackward() } }
  }

  override func copy(_ sender: Any?) {
    super.copy(sender)
    onCopy?()
  }

  override var keyCommands: [UIKeyCommand]? {
    let commands = [UIKeyCommand.inputUpArrow, UIKeyCommand.inputDownArrow].flatMap { input in
      [UIKeyModifierFlags.command, [.command, .shift]].map { flags in
        let command = UIKeyCommand(
          input: input, modifierFlags: flags, action: #selector(goToEnd(_:)))
        command.wantsPriorityOverSystemBehavior = true
        return command
      }
    }
    let replays = [UIKeyModifierFlags.command, [.command, .shift]].map { flags in
      let command = UIKeyCommand(input: "z", modifierFlags: flags, action: #selector(replay(_:)))
      command.wantsPriorityOverSystemBehavior = true
      return command
    }
    return (super.keyCommands ?? []) + commands + replays
  }

  @objc private func replay(_ key: UIKeyCommand) {
    if key.modifierFlags.contains(.shift) { history.redo() } else { history.undo() }
  }

  @objc private func goToEnd(_ key: UIKeyCommand) {
    let command = WritingEndCommand(
      key.input == UIKeyCommand.inputUpArrow ? .start : .end,
      extendsSelection: key.modifierFlags.contains(.shift))
    guard onEndCommand?(command) != true, let selected = selectedTextRange else { return }
    let end = command.end == .start ? beginningOfDocument : endOfDocument
    let kept =
      !command.extendsSelection ? end : command.end == .start ? selected.end : selected.start
    selectedTextRange = textRange(from: kept, to: end)
    scrollRangeToVisible(selectedRange)
  }
}

extension PhoneWritingTextView: WritingTextView {
  var shownText: String { text }
  var shownSelection: NSRange {
    get { selectedRange }
    set { selectedRange = newValue }
  }
  var hasComposition: Bool { isComposing || markedTextRange != nil }

  func takeEdits(as file: EditorFileView) {
    if isEditable != file.takesEdits { isEditable = file.takesEdits }
  }
}

extension WritingChangeCoordinator where TextView == PhoneWritingTextView {
  /// The phone's panes paint their text view with its text.
  func takePalette() {}

  /// The text view gives the keyboard away. What it still composes is typed, also when UIKit
  /// ended the composition without a word.
  func endEditing() {
    if textView.markedTextRange != nil { textView.unmarkText() }
    sendChange()
  }

  /// Hears from the text view what its delegate is not told.
  func listen() {
    // A prediction is drawn as composed text, and is not the person's.
    textView.inlinePredictionType = .no
    textView.onHistory = { [weak self] in _ = self?.replayHistory($0) }
    textView.onEndCommand = { [weak self] in
      guard let self else { return false }
      return client.does($0, in: fileId)
    }
    textView.onCopy = { [weak self] in self?.copied() }
    textView.onDelete = { [weak self] in self?.keeps("") ?? false }
    textView.onCompose = { [weak self] in self?.mayCompose() ?? true }
    textView.onComposed = { [weak self] in
      self?.sendChange()
      Task { self?.redraw() }
    }
  }
}

extension UITextView {
  /// Scrolls to where a jump put the caret, once its page is laid out.
  func showLanding() {
    Task { [weak self] in
      guard let self else { return }
      scrollRangeToVisible(selectedRange)
    }
  }
}
