import SwiftUI

#if os(macOS)
  import AppKit
#endif

// The two places a file of this computer can turn into a path inside a text, and the one rule
// they ask (contract 22, section 7): `EngineClient.sharesHostFiles`. A text view of a document
// derives from `HostFileTextView`; a SwiftUI field or editor takes `keepsHostPathsOut`.

/// What a change of a text put into it that is a file of this computer.
enum HostPathText {
  /// The files of `files` whose path the change from `old` to `new` added. `files` is asked only
  /// when the change put in more than one character at once with a separator among them, as a drop
  /// or a paste does and typing does not.
  static func files(added new: String, to old: String, from files: () -> [URL]) -> [URL] {
    let (before, after) = (Array(old), Array(new))
    var head = 0
    while head < min(before.count, after.count), before[head] == after[head] { head += 1 }
    var tail = 0
    while tail < min(before.count, after.count) - head,
      before[before.count - 1 - tail] == after[after.count - 1 - tail]
    {
      tail += 1
    }
    let put = after[head..<(after.count - tail)]
    guard put.count > 1, put.contains("/") else { return [] }
    func count(_ path: String, in text: String) -> Int {
      text.components(separatedBy: path).count
    }
    var seen: Set<String> = []
    return files().filter {
      count($0.path, in: new) > count($0.path, in: old)
        && seen.insert($0.standardizedFileURL.path).inserted
    }
  }
}

#if os(macOS)
  /// The text view of a pane's document. Left to itself AppKit writes the path of a dropped or
  /// pasted file into the text; a document of another machine refuses that file.
  ///
  /// Text that is composed (a dead key, an input method) stays in the text view, which the document
  /// does not hear of, until the composition ends. It is then one insertion, like a typed letter.
  @MainActor open class HostFileTextView: NSTextView, PaneKeyboardView {
    /// The client of the engine whose document this is.
    public weak var documentEngine: EngineClient?
    /// Runs after every click, also one that leaves the selection as it was, of which the text
    /// view tells nothing else.
    public var onClick: (() -> Void)?
    /// Runs before text is composed (a dead key, an input method). True: it is not, because the
    /// caret is not on screen and its page is on its way.
    public var onCompose: (() -> Bool)?
    /// Runs when a composition ends with text, which is out of the text view and not yet in the
    /// document. The selection of the text view is where it goes: a page that waited is drawn now.
    public var onCommit: (() -> Void)?
    /// Runs when the composition is over, however it ended.
    public var onComposed: (() -> Void)?
    /// Runs after the selection was copied, on its way to a cut too.
    public var onCopy: (() -> Void)?
    /// AppKit is changing the text that is composed.
    public private(set) var isComposing = false
    /// When the text takes the window's keyboard.
    public let keyboard = PaneKeyboard()
    /// False behind another tab: a text nobody sees takes no key, even one that still has the
    /// keyboard, for it would go into a file.
    public var takesKeys: Bool { keyboard.state.shown }
    /// Tells the person that a key was not taken. A test counts instead.
    var beep: () -> Void = { NSSound.beep() }

    /// Whether a key press is refused, which is heard.
    public func refusesKey() -> Bool {
      if !takesKeys { beep() }
      return !takesKeys
    }

    /// The items of the Edit menu that change the text reach it without a key press.
    open override func validateUserInterfaceItem(_ item: any NSValidatedUserInterfaceItem) -> Bool {
      takesKeys && super.validateUserInterfaceItem(item)
    }

    open override var acceptsFirstResponder: Bool { takesKeys && super.acceptsFirstResponder }

    open override func viewDidMoveToWindow() {
      super.viewDidMoveToWindow()
      keyboard.moved(self)
    }

    open override func mouseDown(with event: NSEvent) {
      super.mouseDown(with: event)
      onClick?()
    }

    /// The file the text is of.
    private(set) var documentFileId: String?

    open override func setMarkedText(
      _ string: Any, selectedRange: NSRange, replacementRange: NSRange
    ) {
      let composed = hasMarkedText()
      var replaced = replacementRange
      if !composed {
        if Self.plain(string)?.isEmpty == true || onCompose?() == true { return }
        // What the composition takes the place of leaves the document first. When that is refused
        // nothing is composed: the text on screen would no longer be the document's.
        if replaced.location != NSNotFound { setSelectedRange(replaced) }
        if !selected.isEmpty {
          selectedRanges = selected
          deleteBackward(nil)
          guard selected.isEmpty else { return }
        }
        replaced = Self.atSelection
      }
      compose {
        super.setMarkedText(string, selectedRange: selectedRange, replacementRange: replaced)
      }
      // AppKit comes here too while a composition is taken out, whose end is told there.
      if composed, !isComposing, !hasMarkedText() { onComposed?() }
    }

    open override func unmarkText() {
      // AppKit comes back here while a commit already takes the marked text.
      guard !isComposing, let composed = takeMarkedText() else { return super.unmarkText() }
      if !composed.isEmpty {
        onCommit?()
        type(composed, at: Self.atSelection)
      }
      onComposed?()
    }

    open override func insertText(_ string: Any, replacementRange: NSRange) {
      // AppKit ends a composition by inserting its text, which stays here too.
      if isComposing { return super.insertText(string, replacementRange: replacementRange) }
      let composed = takeMarkedText() != nil
      if composed { onCommit?() }
      type(string, at: composed ? Self.atSelection : replacementRange)
      if composed { onComposed?() }
    }

    /// Puts `text` in place of `ranges` in the document. False: AppKit does, which asks the
    /// delegate as for every other change.
    open func types(_ text: String, over ranges: [NSRange]) -> Bool { false }

    open override func shouldChangeText(
      inRanges affectedRanges: [NSValue], replacementStrings: [String]?
    ) -> Bool {
      isComposing
        ? isEditable
        : super.shouldChangeText(inRanges: affectedRanges, replacementStrings: replacementStrings)
    }

    private static let atSelection = NSRange(location: NSNotFound, length: 0)

    /// What is selected, without the carets that select nothing.
    private var selected: [NSValue] { selectedRanges.filter { $0.rangeValue.length > 0 } }

    private func type(_ string: Any, at replaced: NSRange) {
      let ranges = replaced.location == NSNotFound ? selectedRanges.map(\.rangeValue) : [replaced]
      if let text = Self.plain(string), types(text, over: ranges) { return }
      super.insertText(string, replacementRange: replaced)
    }

    private func compose(_ change: () -> Void) {
      let wasComposing = isComposing
      isComposing = true
      defer { isComposing = wasComposing }
      change()
    }

    /// Ends the composition and takes its text out of the text view, with the caret where it was.
    private func takeMarkedText() -> String? {
      guard hasMarkedText() else { return nil }
      let marked = markedRange()
      let text = (string as NSString).substring(with: marked)
      compose {
        super.unmarkText()
        textStorage?.replaceCharacters(in: marked, with: "")
        setSelectedRange(NSRange(location: marked.location, length: 0))
      }
      return text
    }

    private static func plain(_ value: Any) -> String? {
      (value as? String) ?? (value as? NSAttributedString)?.string
    }

    /// What every update takes from the file: which one it is, and whether the text is edited,
    /// or only read, selected and copied.
    public func takeEdits(as file: EditorFileView) {
      documentFileId = file.file.fileId
      if isEditable != file.takesEdits { isEditable = file.takesEdits }
    }

    /// AppKit's text view gives the keyboard away at Return and Tab while it is read-only: a copy
    /// would then reach nothing. Here they do nothing.
    open override func keyDown(with event: NSEvent) {
      if refusesKey() { return }
      if !isEditable, !event.modifierFlags.contains(.control),
        let key = event.charactersIgnoringModifiers, Self.keysThatLeave.contains(key)
      {
        return
      }
      super.keyDown(with: event)
    }

    /// Return, Enter, Tab and Shift+Tab.
    private static let keysThatLeave: Set<String> = ["\r", "\u{3}", "\t", "\u{19}"]

    private func refuses(_ pasteboard: NSPasteboard) -> Bool {
      documentEngine?.refuseHostFiles(pasteboard) == true
    }

    open override func copy(_ sender: Any?) {
      super.copy(sender)
      onCopy?()
    }

    open override func paste(_ sender: Any?) {
      if !refuses(.general) { super.paste(sender) }
    }

    /// Where a paste, a drop and a service's answer all reach the text.
    open override func readSelection(
      from pboard: NSPasteboard, type: NSPasteboard.PasteboardType
    ) -> Bool {
      refuses(pboard) ? false : super.readSelection(from: pboard, type: type)
    }

    open override func performDragOperation(_ sender: any NSDraggingInfo) -> Bool {
      refuses(sender.draggingPasteboard) ? false : super.performDragOperation(sender)
    }
  }
#endif

/// A SwiftUI text field hands a drop or a paste to a field editor no subclass can reach, so the
/// path is taken back out of the text it went into. `take` receives the files instead, where
/// something can send their bytes; elsewhere the person is told why nothing happened.
struct HostPathGuard: ViewModifier {
  @Binding var text: String
  let client: EngineClient
  var take: (([URL]) -> Void)?
  #if os(macOS)
    var pasteboards: () -> [NSPasteboard] = { [NSPasteboard(name: .drag), .general] }
  #endif

  func body(content: Content) -> some View {
    #if os(macOS)
      content.onChange(of: text) { old, _ in
        guard !client.sharesHostFiles, !added(to: old).isEmpty else { return }
        // A field that has not been drawn with the path keeps showing it when the text goes back
        // to what the field last knew, so every view of the text (a pane in two windows has one
        // draft) is drawn with the path before it is taken out.
        DispatchQueue.main.async { takeOut(to: old) }
      }
    #else
      content
    #endif
  }

  #if os(macOS)
    /// The text is read as it is now, not as the change made it: another `onChange` may have
    /// written over it, and the guard of another view may have left nothing to take.
    private func added(to old: String) -> [URL] {
      HostPathText.files(added: text, to: old) {
        pasteboards().flatMap { pasteboard in
          pasteboard.readObjects(
            forClasses: [NSURL.self], options: [.urlReadingFileURLsOnly: true]) as? [URL] ?? []
        }
      }
    }

    private func takeOut(to old: String) {
      let files = added(to: old)
      guard !files.isEmpty else { return }
      // Nothing says that a busy app has drawn the other window by now.
      for window in NSApplication.shared.windows {
        window.contentView?.layoutSubtreeIfNeeded()
      }
      text = old
      if let take { take(files) } else { client.reportHostFileRefused() }
    }
  #endif
}

extension View {
  /// Keeps the path of a file of this computer out of `text` when its engine is another machine.
  public func keepsHostPathsOut(
    of text: Binding<String>, for client: EngineClient, take: (([URL]) -> Void)? = nil
  ) -> some View {
    modifier(HostPathGuard(text: text, client: client, take: take))
  }
}
