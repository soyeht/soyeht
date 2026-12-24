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
    return files().filter { count($0.path, in: new) > count($0.path, in: old) }
  }
}

#if os(macOS)
  /// The text view of a pane's document. Left to itself AppKit writes the path of a dropped or
  /// pasted file into the text; a document of another machine refuses that file.
  @MainActor open class HostFileTextView: NSTextView {
    /// The client of the engine whose document this is.
    public weak var documentEngine: EngineClient?
    /// Runs after every click, also one that leaves the selection as it was, of which the text
    /// view tells nothing else.
    public var onClick: (() -> Void)?
    /// Runs before text is composed (a dead key, an input method). True: it is not, because the
    /// caret is not on screen and its page is on its way.
    public var onCompose: (() -> Bool)?
    /// Runs when the composition is over, however it ended.
    public var onComposed: (() -> Void)?
    /// Runs after the selection was copied, on its way to a cut too.
    public var onCopy: (() -> Void)?
    /// A call that may end a composition is being made, which may make another such call.
    private var isComposing = false

    open override func mouseDown(with event: NSEvent) {
      super.mouseDown(with: event)
      onClick?()
    }

    open override func setMarkedText(
      _ string: Any, selectedRange: NSRange, replacementRange: NSRange
    ) {
      if !hasMarkedText(), onCompose?() == true { return }
      composing {
        super.setMarkedText(
          string, selectedRange: selectedRange, replacementRange: replacementRange)
      }
    }

    open override func unmarkText() { composing { super.unmarkText() } }

    open override func insertText(_ string: Any, replacementRange: NSRange) {
      composing { super.insertText(string, replacementRange: replacementRange) }
    }

    private func composing(_ change: () -> Void) {
      guard !isComposing else { return change() }
      let composed = hasMarkedText()
      isComposing = true
      change()
      isComposing = false
      if composed, !hasMarkedText() { onComposed?() }
    }

    /// What every update takes from the file: whether the text is edited, or only read, selected
    /// and copied.
    public func takeEdits(as file: EditorFileView) {
      if isEditable != file.takesEdits { isEditable = file.takesEdits }
    }

    /// AppKit's text view gives the keyboard away at Return and Tab while it is read-only: a copy
    /// would then reach nothing. Here they do nothing.
    open override func keyDown(with event: NSEvent) {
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
        guard !client.sharesHostFiles else { return }
        // Read as it is now, not as this change made it: another `onChange` may have written over
        // it, and a text shown by two views (a pane in two windows has one draft) is seen by two
        // guards, the second of which finds that the first left nothing to take.
        let added = HostPathText.files(added: text, to: old) {
          pasteboards().flatMap { pasteboard in
            pasteboard.readObjects(
              forClasses: [NSURL.self], options: [.urlReadingFileURLsOnly: true]) as? [URL] ?? []
          }
        }
        guard !added.isEmpty else { return }
        text = old
        if let take { take(added) } else { client.reportHostFileRefused() }
      }
    #else
      content
    #endif
  }
}

extension View {
  /// Keeps the path of a file of this computer out of `text` when its engine is another machine.
  public func keepsHostPathsOut(
    of text: Binding<String>, for client: EngineClient, take: (([URL]) -> Void)? = nil
  ) -> some View {
    modifier(HostPathGuard(text: text, client: client, take: take))
  }
}
