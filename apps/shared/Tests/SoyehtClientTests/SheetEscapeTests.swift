#if os(macOS)
  import AppKit
  import SwiftUI
  import Testing
  @testable import SoyehtClient

  @MainActor private final class Presses { var closed = 0, sent = 0 }

  @MainActor private func shown(_ content: some View) async throws -> NSWindow {
    _ = NSApplication.shared
    let window = NSWindow(
      contentRect: NSRect(x: 0, y: 0, width: 400, height: 300), styleMask: [.titled],
      backing: .buffered, defer: false)
    window.isReleasedWhenClosed = false
    window.contentView = NSHostingView(rootView: content.frame(width: 400, height: 300))
    window.contentView?.layoutSubtreeIfNeeded()
    try await Task.sleep(for: .milliseconds(120))
    return window
  }

  @MainActor func keyPress(
    _ key: String, code: UInt16, _ flags: NSEvent.ModifierFlags = [], in window: NSWindow
  ) throws -> NSEvent {
    try #require(
      NSEvent.keyEvent(
        with: .keyDown, location: .zero, modifierFlags: flags, timestamp: 0,
        windowNumber: window.windowNumber, context: nil, characters: key,
        charactersIgnoringModifiers: key, isARepeat: false, keyCode: code))
  }

  @MainActor private func textView(in view: NSView?) -> NSTextView? {
    view as? NSTextView ?? view?.subviews.lazy.compactMap { textView(in: $0) }.first
  }

  @MainActor private func pressEscape(in sheet: NSWindow, editing: Bool) async throws {
    sheet.makeFirstResponder(editing ? try #require(textView(in: sheet.contentView)) : nil)
    // SwiftUI hears of the new focus after this turn of the run loop.
    try await Task.sleep(for: .milliseconds(120))
    sheet.sendEvent(try keyPress("\u{1b}", code: 53, in: sheet))
    try await Task.sleep(for: .milliseconds(50))
  }

  @Suite("Escape in a sheet") @MainActor struct SheetEscapeTests {
    @Test(
      "Escape closes the sheet once, with a text being edited and with nothing chosen",
      arguments: [true, false])
    func escapeClosesTheSheet(editing: Bool) async throws {
      let presses = Presses()
      let sheet = try await shown(
        TextEditor(text: .constant("persona")).closesOnEscape { presses.closed += 1 })
      defer { sheet.close() }
      try await pressEscape(in: sheet, editing: editing)
      #expect(presses.closed == 1)
    }

    @Test("Escape closes the avatar screen", arguments: [true, false])
    func escapeClosesTheAvatarScreen(editing: Bool) async throws {
      let presses = Presses()
      let client = EngineClient(socket: "/tmp/sn-render-only/engine.sock")
      let sheet = try await shown(
        AvatarSettingsSheet(client: client, workspaceId: "w", style: .standard) {
          presses.closed += 1
        })
      defer { sheet.close() }
      try await pressEscape(in: sheet, editing: editing)
      #expect(presses.closed == 1)
    }

    /// AppKit offers a Command key of the key window to the other windows as well, on their own
    /// terms. A pane's button must not be pressed that way by a key meant for the sheet over it.
    @Test("A Command key in a sheet presses no button of the window under it")
    func aCommandKeyOfASheetStaysOutOfThePanes() async throws {
      let presses = Presses()
      let panes = try await shown(
        Button("Send") { presses.sent += 1 }.keyboardShortcut(.return, modifiers: .command))
      let sheet = try await shown(TextEditor(text: .constant("persona")))
      defer {
        sheet.close()
        panes.close()
      }
      let key = try keyPress("\r", code: 36, .command, in: sheet)
      NSApp.sendEvent(key)
      #expect(!sheet.performKeyEquivalent(with: key))
      #expect(presses.sent == 0)
      #expect(panes.performKeyEquivalent(with: key))
      #expect(presses.sent == 1)
    }
  }
#endif
