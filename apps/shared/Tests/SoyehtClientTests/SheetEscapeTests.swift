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

  @MainActor private func views(in view: NSView?) -> [NSView] {
    view.map { [$0] + $0.subviews.flatMap { views(in: $0) } } ?? []
  }

  @MainActor private func textView(in view: NSView?) -> NSTextView? {
    views(in: view).lazy.compactMap { $0 as? NSTextView }.first
  }

  /// `holder` is what has the keyboard in the sheet, if anything has.
  @MainActor private func pressEscape(
    in sheet: NSWindow, on holder: NSView?, _ presses: Presses
  ) async throws {
    sheet.makeFirstResponder(holder)
    #expect(await settles(within: 10000) { presses.editing == (holder != nil) })
    sheet.sendEvent(try keyPress("\u{1b}", code: 53, in: sheet))
  }

  /// A sheet with a field of one line and a text of many.
  private struct Draft: View {
    var body: some View {
      VStack {
        TextField("Name", text: .constant("name"))
        TextEditor(text: .constant("persona"))
        Button("Create") {}
      }
    }
  }

  @Suite("Escape in a sheet") @MainActor struct SheetEscapeTests {
    @Test(
      "Escape closes the sheet once, whatever has the keyboard", arguments: ["", "field", "text"])
    func escapeClosesTheSheet(from holder: String) async throws {
      try await LentFieldEditor.take()
      defer { LentFieldEditor.giveBack() }
      let presses = Presses()
      let sheet = await shown(Draft().closesOnEscape { presses.closed += 1 }, presses)
      defer { sheet.close() }
      let content = views(in: sheet.contentView)
      let keyboard = content.first {
        switch holder {
        case "field": $0 is NSTextField
        case "text": $0 is NSTextView
        default: false
        }
      }
      #expect((keyboard == nil) == holder.isEmpty)
      try await pressEscape(in: sheet, on: keyboard, presses)
      #expect(presses.closed == 1)
    }

    @Test func whatIsInTheSheetHearsEscapeBeforeIt() async throws {
      let presses = Presses()
      var ended = 0
      let sheet = await shown(
        TextEditor(text: .constant("name")).onExitCommand { ended += 1 }
          .closesOnEscape { presses.closed += 1 }, presses)
      defer { sheet.close() }
      try await pressEscape(in: sheet, on: textView(in: sheet.contentView), presses)
      #expect(ended == 1 && presses.closed == 0)
    }

    /// Tab stops only on what the sheet draws. A hidden button for Escape is a stop while the
    /// system's keyboard navigation is on, so what hears Escape is looked for by its kind too.
    @Test func closingOnEscapeAddsNoStopForTheKeyboard() async throws {
      func stops(_ content: [NSView]) -> Int {
        content.filter { $0.acceptsFirstResponder || $0.canBecomeKeyView }.count
      }
      let plain = await shown(Draft(), Presses())
      defer { plain.close() }
      let sheet = await shown(Draft().closesOnEscape {}, Presses())
      defer { sheet.close() }
      let content = views(in: sheet.contentView)
      #expect(content.filter { $0 is EscapeKeyView }.count == 1)
      #expect(stops(content) == stops(views(in: plain.contentView)))
    }

    @Test func escapeEndsAWordBeingComposedAndNotTheSheet() throws {
      _ = NSApplication.shared
      var closed = 0
      let (escape, text) = (EscapeKeyView { closed += 1 }, NSTextView())
      let window = NSWindow(
        contentRect: NSRect(x: 0, y: 0, width: 200, height: 40), styleMask: .titled,
        backing: .buffered, defer: false)
      window.isReleasedWhenClosed = false
      defer { window.close() }
      for view in [escape, text] { window.contentView?.addSubview(view) }
      window.makeFirstResponder(text)
      text.setMarkedText(
        "ka", selectedRange: NSRange(location: 2, length: 0),
        replacementRange: NSRange(location: NSNotFound, length: 0))
      #expect(text.hasMarkedText())
      let key = try keyPress("\u{1b}", code: 53, in: window)
      #expect(!escape.performKeyEquivalent(with: key) && closed == 0)
      text.unmarkText()
      #expect(escape.performKeyEquivalent(with: key) && closed == 1)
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
      let text = try #require(textView(in: sheet.contentView))
      try await pressEscape(in: sheet, on: editing ? text : nil, presses)
      #expect(presses.closed == 1)
    }
  }
#endif
