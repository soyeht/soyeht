#if os(macOS)
  import AppKit
  import SwiftUI
  import Testing
  @testable import SoyehtClient

  @MainActor private final class Presses {
    var closed = 0
    var editing = false
  }

  /// The content of a sheet, saying when SwiftUI knows that something in it has the keyboard.
  private struct Watched<Content: View>: View {
    let presses: Presses
    let content: Content
    @FocusState private var focused: Bool

    var body: some View {
      content.focused($focused).onChange(of: focused) { _, now in presses.editing = now }
    }
  }

  @MainActor private func shown(_ content: some View, _ presses: Presses) async -> NSWindow {
    _ = NSApplication.shared
    let window = NSWindow(
      contentRect: NSRect(x: 0, y: 0, width: 400, height: 300), styleMask: [.titled],
      backing: .buffered, defer: false)
    window.isReleasedWhenClosed = false
    window.contentView = NSHostingView(
      rootView: Watched(presses: presses, content: content).frame(width: 400, height: 300))
    window.contentView?.layoutSubtreeIfNeeded()
    #expect(await settles(within: 10000) { textView(in: window.contentView) != nil })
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

  @MainActor private func pressEscape(
    in sheet: NSWindow, editing: Bool, _ presses: Presses
  ) async throws {
    sheet.makeFirstResponder(editing ? try #require(textView(in: sheet.contentView)) : nil)
    #expect(await settles(within: 10000) { presses.editing == editing })
    sheet.sendEvent(try keyPress("\u{1b}", code: 53, in: sheet))
  }

  @Suite("Escape in a sheet") @MainActor struct SheetEscapeTests {
    @Test(
      "Escape closes the sheet once, with a text being edited and with nothing chosen",
      arguments: [true, false])
    func escapeClosesTheSheet(editing: Bool) async throws {
      let presses = Presses()
      let sheet = await shown(
        TextEditor(text: .constant("persona")).closesOnEscape { presses.closed += 1 }, presses)
      defer { sheet.close() }
      try await pressEscape(in: sheet, editing: editing, presses)
      #expect(presses.closed == 1)
    }

    @Test("Escape closes the avatar screen", arguments: [true, false])
    func escapeClosesTheAvatarScreen(editing: Bool) async throws {
      let presses = Presses()
      let client = EngineClient(socket: "/tmp/sn-render-only/engine.sock")
      let sheet = await shown(
        AvatarSettingsSheet(client: client, workspaceId: "w", style: .standard) {
          presses.closed += 1
        }, presses)
      defer { sheet.close() }
      try await pressEscape(in: sheet, editing: editing, presses)
      #expect(presses.closed == 1)
    }
  }
#endif
