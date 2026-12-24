#if os(macOS)
  import AppKit
  import SoyehtTheme
  import SwiftUI
  import Testing

  @testable import SoyehtClient

  @MainActor private func key(
    _ characters: String, _ flags: NSEvent.ModifierFlags = []
  ) throws -> NSEvent {
    try #require(
      NSEvent.keyEvent(
        with: .keyDown, location: .zero, modifierFlags: flags, timestamp: 0, windowNumber: 0,
        context: nil, characters: characters, charactersIgnoringModifiers: characters,
        isARepeat: false, keyCode: 0))
  }

  @MainActor @Test func escapeAndCommandPeriodGiveTheAnswerAndNoOtherKeyDoes() throws {
    var given = 0
    let view = EscapeKeyView { given += 1 }
    #expect(view.performKeyEquivalent(with: try key("\u{1B}")))
    #expect(view.performKeyEquivalent(with: try key(".", .command)))
    #expect(given == 2)

    for other in [
      try key("\r"), try key(" "), try key("\t"), try key("."), try key("\u{1B}", .command),
      try key("\u{1B}", .option),
    ] {
      #expect(!view.performKeyEquivalent(with: other))
    }
    #expect(given == 2)
  }

  /// A sheet's keyboard order holds its buttons and nothing else.
  @MainActor @Test func escapeIsCaughtByAViewThatNeverTakesTheKeyboard() {
    let view = EscapeKeyView {}
    #expect(!view.acceptsFirstResponder)
    #expect(!view.canBecomeKeyView)
    #expect(!view.isAccessibilityElement())
    #expect(view.hitTest(.zero) == nil)
  }

  @MainActor @Test func aFieldEditorSelectsInThePaletteAndAnotherTextViewIsLeftAlone() throws {
    let observation = FieldEditorSelection.install()
    defer { NotificationCenter.default.removeObserver(observation) }
    // Never shown: a window gives its field the field editor without being on screen.
    let window = NSWindow(
      contentRect: NSRect(x: 0, y: 0, width: 200, height: 40), styleMask: .borderless,
      backing: .buffered, defer: false)
    let field = NSTextField(string: "Edit idea")
    window.contentView?.addSubview(field)
    field.selectText(nil)
    let editor = try #require(field.currentEditor() as? NSTextView)
    #expect(editor.isFieldEditor)
    let drawn = editor.selectedTextAttributes[.backgroundColor] as? NSColor
    #expect(
      drawn?.usingColorSpace(.sRGB)
        == NSColor(SoyehtThemeColors.selection).usingColorSpace(.sRGB))

    let plain = NSTextView()
    let before = plain.selectedTextAttributes[.backgroundColor] as? NSColor
    plain.string = "text of its own"
    plain.setSelectedRange(NSRange(location: 0, length: 4))
    #expect(plain.selectedTextAttributes[.backgroundColor] as? NSColor == before)
  }
#endif
