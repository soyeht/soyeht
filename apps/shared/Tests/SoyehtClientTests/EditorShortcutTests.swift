import SoyehtProtocol
import Testing

@testable import SoyehtClient

@Test func editorShortcutsAllCarryCommandAndDoNotCollide() {
  #expect(EditorShortcut.softWrap != EditorShortcut.projectPanel)
  #expect(EditorShortcut.softWrap.option && !EditorShortcut.softWrap.shift)
}

#if os(macOS)
  import AppKit

  /// A window never shown is not the key one, which is the only one a pane answers Command keys in.
  final class KeyWindow: NSWindow {
    var isKey = true
    override var isKeyWindow: Bool { isKey }
  }

  /// Delivers a key event in AppKit's order: a Command key event goes to the window's views
  /// and then the main menu as a key equivalent; whatever is left reaches the first responder
  /// as typing.
  @MainActor private func deliver(_ event: NSEvent, in window: NSWindow, menu: NSMenu) {
    if event.modifierFlags.contains(.command) {
      if window.performKeyEquivalent(with: event) { return }
      if menu.performKeyEquivalent(with: event) { return }
    }
    window.sendEvent(event)
  }

  @MainActor private func keyDown(
    _ characters: String, key: String, keyCode: UInt16, flags: NSEvent.ModifierFlags,
    window: NSWindow
  ) -> NSEvent {
    NSEvent.keyEvent(
      with: .keyDown, location: .zero, modifierFlags: flags, timestamp: 0,
      windowNumber: window.windowNumber, context: nil, characters: characters,
      charactersIgnoringModifiers: key, isARepeat: false, keyCode: keyCode)!
  }

  @MainActor private func type(
    _ key: String, _ code: UInt16, _ flags: NSEvent.ModifierFlags = [], in window: NSWindow,
    menu: NSMenu
  ) {
    deliver(
      keyDown(key, key: key, keyCode: code, flags: flags, window: window), in: window, menu: menu)
  }

  /// A window that is never shown, with `view` in all of it and the keyboard in `view`.
  @MainActor private func windowWithKeyboard(in view: NSView) -> NSWindow {
    let window = KeyWindow(
      contentRect: NSRect(x: 0, y: 0, width: 400, height: 300), styleMask: [.titled],
      backing: .buffered, defer: false)
    view.frame = window.contentView!.bounds
    window.contentView!.addSubview(view)
    #expect(window.makeFirstResponder(view))
    return window
  }

  @MainActor private final class Counter: NSObject {
    var count = 0
    @objc func fire(_ sender: Any?) { count += 1 }
  }

  /// The View menu item, built from the same shortcut the Mac menu uses.
  @MainActor private func viewMenu(_ counter: Counter) -> NSMenu {
    let menu = NSMenu()
    let item = NSMenuItem(
      title: "Soft Wrap", action: #selector(Counter.fire(_:)),
      keyEquivalent: EditorShortcut.softWrap.key)
    item.keyEquivalentModifierMask = EditorShortcut.softWrap.modifierFlags
    item.target = counter
    menu.addItem(item)
    return menu
  }

  /// Cmd+Option+Z on a focused editor text view toggles soft wrap once and types nothing,
  /// while Option+Z, the shortcut it replaced, is text that reaches the file.
  @MainActor @Test func softWrapKeyTogglesInTheFocusedEditorAndTypesNothing() throws {
    let textView = EditorKeyCommandTextView()
    let window = windowWithKeyboard(in: textView)
    textView.string = "abc"
    var toggles = 0
    textView.onToggleSoftWrap = { toggles += 1 }
    let menuCounter = Counter()
    let menu = viewMenu(menuCounter)
    textView.setSelectedRange(NSRange(location: 3, length: 0))

    let softWrap = keyDown(
      "Ω", key: "z", keyCode: 6, flags: [.command, .option], window: window)
    #expect(EditorShortcut.softWrap.matches(softWrap))
    deliver(softWrap, in: window, menu: menu)
    #expect(toggles == 1)
    #expect(menuCounter.count == 0, "the editor handled it; the menu must not toggle again")
    #expect(textView.string == "abc")

    // Plain Cmd+Z is not soft wrap.
    #expect(
      !EditorShortcut.softWrap.matches(
        keyDown("z", key: "z", keyCode: 6, flags: [.command], window: window)))

    // The old Option+Z is a character: delivered the same way, it is typed.
    deliver(
      keyDown("Ω", key: "z", keyCode: 6, flags: [.option], window: window), in: window, menu: menu)
    #expect(toggles == 1)
    #expect(textView.string == "abcΩ")
  }

  /// Cmd+Shift+Delete discards only while the text is read-only; no other key ever does.
  @MainActor @Test func onlyTheDiscardKeyDiscardsAndOnlyWhileTypingIsPaused() {
    let textView = EditorKeyCommandTextView()
    let window = windowWithKeyboard(in: textView)
    textView.string = "abc"
    var discards = 0
    textView.onDiscardRefusedEdits = { discards += 1 }
    func press(_ key: String, _ code: UInt16, _ flags: NSEvent.ModifierFlags = []) {
      type(key, code, flags, in: window, menu: NSMenu())
    }

    press("\u{7F}", 51, [.command, .shift])
    #expect(discards == 0)

    textView.isEditable = false
    #expect(window.firstResponder === textView)
    textView.string = "abc"
    for flags in [[], .command, .shift, [.command, .shift]] as [NSEvent.ModifierFlags] {
      press("\r", 36, flags)
      press("\u{1B}", 53, flags)
      press("\t", 48, flags)
      press("\u{19}", 48, flags)
    }
    // The keyboard stays in the text, or neither a copy nor the discard key would reach it.
    #expect(window.firstResponder === textView)
    press("\u{7F}", 51)
    press("\u{7F}", 51, .command)
    #expect(discards == 0)
    #expect(textView.string == "abc")

    press("\u{7F}", 51, [.command, .shift])
    #expect(discards == 1)
  }

  /// The text view of a writing document. It keeps what Command-C copies away from the clipboard
  /// of the person who runs the tests.
  @MainActor private final class CopyingTextView: HostFileTextView {
    var copied: String?
    override func copy(_ sender: Any?) {
      copied = (string as NSString).substring(with: selectedRange())
    }
  }

  /// Sends a menu's key where AppKit sends it: to the view that has the keyboard.
  @MainActor private final class FirstResponderTarget: NSObject {
    weak var window: NSWindow?
    @objc func copy(_ sender: Any?) { send(#selector(NSText.copy(_:))) }
    @objc func selectAll(_ sender: Any?) { send(#selector(NSResponder.selectAll(_:))) }
    private func send(_ action: Selector) {
      _ = window?.firstResponder?.tryToPerform(action, with: nil)
    }
  }

  /// A paused text of a document keeps the keyboard at the keys that would give it away, so the
  /// copy that follows them has the text.
  @MainActor @Test(arguments: ["\r", "\u{3}", "\t", "\u{19}"])
  func aPausedDocumentIsCopiedAfterAKeyThatLeavesAReadOnlyText(key: String) {
    let textView = CopyingTextView()
    let window = windowWithKeyboard(in: textView)
    let next = NSTextField()
    window.contentView?.addSubview(next)
    textView.nextKeyView = next
    textView.string = "typed and not sent"
    let target = FirstResponderTarget()
    target.window = window
    let menu = NSMenu()
    for (action, key) in [
      (#selector(FirstResponderTarget.copy(_:)), "c"),
      (#selector(FirstResponderTarget.selectAll(_:)), "a"),
    ] {
      menu.addItem(withTitle: key, action: action, keyEquivalent: key).target = target
    }
    var view = EditorFileView(
      file: FileDocument(
        fileId: "f", paneId: "p", workspaceId: "w", path: "a.txt", language: .plain_text,
        revision: "1", diskRevision: "1", lineCount: 1, byteCount: "1", dirty: true,
        conflicted: false, watching: true))
    view.refusal = .full
    textView.takeEdits(as: view)

    type(key, key == "\r" ? 36 : key == "\u{3}" ? 76 : 48, in: window, menu: menu)
    type("a", 0, .command, in: window, menu: menu)
    type("c", 8, .command, in: window, menu: menu)
    #expect(textView.copied == "typed and not sent")

    // The pause over, the same key types again.
    view.refusal = nil
    textView.takeEdits(as: view)
    type("x", 7, in: window, menu: menu)
    #expect(textView.string == "x")
  }

  /// With the find field focused, the menu item catches the same key and nothing is typed.
  @MainActor @Test func softWrapKeyReachesTheMenuFromTheFindField() throws {
    let field = NSTextField()
    let window = windowWithKeyboard(in: field)
    field.stringValue = "needle"
    let counter = Counter()
    let menu = viewMenu(counter)

    deliver(
      keyDown("Ω", key: "z", keyCode: 6, flags: [.command, .option], window: window),
      in: window, menu: menu)
    #expect(counter.count == 1)
    #expect(field.currentEditor()?.string ?? field.stringValue == "needle")
  }
#endif
