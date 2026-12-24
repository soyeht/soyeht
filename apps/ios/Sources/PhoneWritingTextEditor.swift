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
  let onFormat: (WritingFormatKind, SoyehtProtocol.TextRange) -> Void
  let onDestination: (WritingFormatKind, SoyehtProtocol.TextRange) -> Void

  func makeCoordinator() -> Coordinator { Coordinator(self) }

  func makeUIView(context: Context) -> UITextView {
    context.coordinator.makeTextView()
  }

  func updateUIView(_ textView: UITextView, context: Context) {
    context.coordinator.parent = self
    context.coordinator.update(textView)
  }

  @MainActor final class Coordinator: NSObject, UITextViewDelegate {
    var parent: PhoneWritingTextEditor
    private let caret = EditorCaretKeeper()
    private var text = WritingViewportText()
    private var rendering = false
    private var renderedFont: WritingFont?
    private var renderedTheme: TerminalColorTheme?

    init(_ parent: PhoneWritingTextEditor) {
      self.parent = parent
    }

    func makeTextView() -> UITextView {
      let textView = PhoneWritingTextView()
      textView.delegate = self
      textView.onHistory = { [weak self] in
        guard let self else { return }
        parent.client.replayWritingHistory(parent.view.file.fileId, $0)
      }
      textView.onEndCommand = { [weak self] in
        guard let self else { return false }
        return parent.client.does($0, in: parent.view.file.fileId)
      }
      textView.onCopy = { [weak self, weak textView] in
        guard let self, let textView else { return }
        parent.client.didCopy(textView.selectedRange, of: text, in: parent.view.file.fileId)
      }
      textView.onDelete = { [weak self, weak textView] in
        guard let self, let textView else { return false }
        return keeps("", in: textView)
      }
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

    func update(_ textView: UITextView) {
      guard parent.view.viewport != nil else { return }
      if textView.isEditable != parent.view.takesEdits {
        textView.isEditable = parent.view.takesEdits
      }
      let theme = SoyehtThemeStore.shared.activeTheme
      let taken = text.take(
        parent.view, selection: textView.selectedRange,
        target: parent.client.editorNavigationTarget, caret: caret, in: parent.client)
      // This pane does not page as it is scrolled, so it shows the page of the caret.
      if taken != nil { caret.bringBack() }
      let needsStyle = renderedFont != parent.document.font || renderedTheme != theme
      guard taken != nil || needsStyle else { return }
      render(in: textView, selection: taken ?? textView.selectedRange)
      textView.accessibilityLabel = "\(parent.accessibilityName), text document"
      renderedFont = parent.document.font
      renderedTheme = theme
      if text.landing() { textView.showLanding() }
    }

    private func render(in textView: UITextView, selection: NSRange) {
      rendering = true
      textView.attributedText = NSAttributedString(string: text.source, attributes: attributes())
      textView.selectedRange = text.clamped(selection)
      textView.typingAttributes = attributes()
      rendering = false
    }

    /// Keeps a key while the caret is not on screen. Then the text view does not take it: it is
    /// put into the text here once the caret's page came. Nothing in `replacement` is Backspace.
    private func keeps(_ replacement: String, in textView: UITextView) -> Bool {
      parent.client.keeps(
        { [weak self, weak textView] in
          if let self, let textView { type(replacement, in: textView) }
        }, for: caret)
    }

    private func type(_ replacement: String, in textView: UITextView) {
      let selection = textView.selectedRange
      let range = replacement.isEmpty ? text.deletion(at: selection) : selection
      guard let range, !keeps(replacement, in: textView),
        let change = parent.client.type(
          replacement, over: range, in: &text, caret: caret, of: parent.view.file.fileId)
      else { return }
      parent.onEditingActivity()
      render(in: textView, selection: NSRange(location: change.cursor, length: 0))
      textView.scrollRangeToVisible(textView.selectedRange)
    }

    func textView(
      _ textView: UITextView, shouldChangeTextIn range: NSRange,
      replacementText: String
    ) -> Bool {
      if range == textView.selectedRange, keeps(replacementText, in: textView) { return false }
      let fileId = parent.view.file.fileId
      guard
        parent.client.type(replacementText, over: range, in: &text, caret: caret, of: fileId) != nil
      else { return false }
      parent.onEditingActivity()
      return true
    }

    func textViewDidChangeSelection(_ textView: UITextView) {
      if !rendering { text.place(caret, at: textView.selectedRange) }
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
      let actions = PhoneWritingMetrics.chromePolicy.plan(
        kind: .text, hasSelection: true
      ).selectionActions
      let format = UIMenu(
        title: "Format", options: .displayInline,
        children: actions.compactMap { menuElement(for: $0, range: wireRange) })
      return UIMenu(children: suggestedActions + [format])
    }

    private func menuElement(
      for chromeAction: WritingChromeAction, range: SoyehtProtocol.TextRange
    ) -> UIMenuElement? {
      let title = chromeAction.title()
      if let kind = chromeAction.directFormat {
        return action(title, image: chromeAction.systemImage, kind: kind, range: range)
      }
      if let kind = chromeAction.destinationFormat {
        return destinationAction(title, image: chromeAction.systemImage, kind: kind, range: range)
      }
      guard !chromeAction.formatChoices.isEmpty else { return nil }
      return UIMenu(
        title: title, image: UIImage(systemName: chromeAction.systemImage),
        children: chromeAction.formatChoices.map {
          action($0.title, kind: $0.kind, range: range)
        })
    }

    private func action(
      _ title: String, image: String? = nil, kind: WritingFormatKind,
      range: SoyehtProtocol.TextRange
    ) -> UIAction {
      UIAction(title: title, image: image.flatMap(UIImage.init(systemName:))) { [weak self] _ in
        guard let self else { return }
        Task { @MainActor in self.parent.onFormat(kind, range) }
      }
    }

    private func destinationAction(
      _ title: String, image: String, kind: WritingFormatKind,
      range: SoyehtProtocol.TextRange
    ) -> UIAction {
      UIAction(title: title, image: UIImage(systemName: image)) { [weak self] _ in
        guard let self else { return }
        Task { @MainActor in self.parent.onDestination(kind, range) }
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
  /// Undo or Redo was asked for, by any of the ways UIKit has.
  var onHistory: ((EditorHistoryDirection) -> Void)?
  private lazy var history: WritingHistoryUndoManager = .init { [weak self] in
    // An Undo would move where the text being composed goes.
    if self?.markedTextRange == nil { self?.onHistory?($0) }
  }

  override var undoManager: UndoManager? { history }

  /// Keeps a Backspace while the caret is not on screen, and says whether it did: at the start of
  /// the text, where the text view then has its own, UIKit tells the delegate of none.
  var onDelete: (() -> Bool)?

  override func deleteBackward() {
    if onDelete?() != true { super.deleteBackward() }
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

extension UITextView {
  /// Scrolls to where a jump put the caret, once its page is laid out.
  func showLanding() {
    Task { [weak self] in
      guard let self else { return }
      scrollRangeToVisible(selectedRange)
    }
  }
}
