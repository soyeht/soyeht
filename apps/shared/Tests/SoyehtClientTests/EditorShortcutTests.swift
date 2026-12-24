import SoyehtProtocol
import Testing

@testable import SoyehtClient

@Test func editorShortcutsAllCarryCommandAndDoNotCollide() {
  #expect(EditorShortcut.softWrap != EditorShortcut.projectPanel)
  #expect(EditorShortcut.softWrap.option && !EditorShortcut.softWrap.shift)
}

#if os(macOS)
  import AppKit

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
    let window = NSWindow(
      contentRect: NSRect(x: 0, y: 0, width: 400, height: 300), styleMask: [.titled],
      backing: .buffered, defer: false)
    let textView = EditorKeyCommandTextView(frame: window.contentView!.bounds)
    window.contentView!.addSubview(textView)
    textView.string = "abc"
    var toggles = 0
    textView.onToggleSoftWrap = { toggles += 1 }
    let menuCounter = Counter()
    let menu = viewMenu(menuCounter)
    #expect(window.makeFirstResponder(textView))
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
    let window = NSWindow(
      contentRect: NSRect(x: 0, y: 0, width: 400, height: 300), styleMask: [.titled],
      backing: .buffered, defer: false)
    let textView = EditorKeyCommandTextView(frame: window.contentView!.bounds)
    window.contentView!.addSubview(textView)
    textView.string = "abc"
    var discards = 0
    textView.onDiscardRefusedEdits = { discards += 1 }
    #expect(window.makeFirstResponder(textView))
    func press(_ key: String, _ code: UInt16, _ flags: NSEvent.ModifierFlags = []) {
      deliver(
        keyDown(key, key: key, keyCode: code, flags: flags, window: window), in: window,
        menu: NSMenu())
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

  /// What Command-C puts on the clipboard, on one of the test's own.
  @MainActor private final class CopyingTextView: EditorKeyCommandTextView {
    let clipboard = NSPasteboard.withUniqueName()
    override func copy(_ sender: Any?) {
      clipboard.clearContents()
      _ = writeSelection(to: clipboard, type: .string)
    }
  }

  /// A pane that has as much waiting as the client keeps takes no keystroke, and gives its text.
  @MainActor @Test func commandCCopiesAllTheTextOfAPaneThatIsFull() {
    let window = NSWindow(
      contentRect: NSRect(x: 0, y: 0, width: 400, height: 300), styleMask: [.titled],
      backing: .buffered, defer: false)
    let textView = CopyingTextView(frame: window.contentView!.bounds)
    defer { textView.clipboard.releaseGlobally() }
    window.contentView!.addSubview(textView)
    textView.string = "typed and not sent"
    let menu = NSMenu()
    for (title, action, key) in [
      ("Copy", #selector(NSText.copy(_:)), "c"),
      ("Select All", #selector(NSText.selectAll(_:)), "a"),
    ] {
      menu.addItem(withTitle: title, action: action, keyEquivalent: key).target = textView
    }
    var view = EditorFileView(
      file: FileDocument(
        fileId: "f", paneId: "p", workspaceId: "w", path: "a.txt", language: .plain_text,
        revision: "1", diskRevision: "1", lineCount: 1, byteCount: "1", dirty: true,
        conflicted: false, watching: true))
    view.refusal = .full
    textView.isEditable = view.takesEdits
    #expect(!textView.isEditable && window.makeFirstResponder(textView))

    func press(_ key: String, _ code: UInt16, _ flags: NSEvent.ModifierFlags = []) {
      deliver(
        keyDown(key, key: key, keyCode: code, flags: flags, window: window), in: window, menu: menu)
    }
    press("\r", 36)
    press("x", 7)
    #expect(window.firstResponder === textView)
    press("a", 0, .command)
    press("c", 8, .command)
    #expect(textView.clipboard.string(forType: .string) == "typed and not sent")
    #expect(textView.string == "typed and not sent")
  }

  /// With the find field focused, the menu item catches the same key and nothing is typed.
  @MainActor @Test func softWrapKeyReachesTheMenuFromTheFindField() throws {
    let window = NSWindow(
      contentRect: NSRect(x: 0, y: 0, width: 400, height: 300), styleMask: [.titled],
      backing: .buffered, defer: false)
    let field = NSTextField(frame: NSRect(x: 10, y: 10, width: 200, height: 24))
    window.contentView!.addSubview(field)
    field.stringValue = "needle"
    let counter = Counter()
    let menu = viewMenu(counter)
    #expect(window.makeFirstResponder(field))

    deliver(
      keyDown("Ω", key: "z", keyCode: 6, flags: [.command, .option], window: window),
      in: window, menu: menu)
    #expect(counter.count == 1)
    #expect(field.currentEditor()?.string ?? field.stringValue == "needle")
  }
#endif
