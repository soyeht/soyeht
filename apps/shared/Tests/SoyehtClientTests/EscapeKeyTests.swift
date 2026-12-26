#if os(macOS)
  import AppKit
  import SoyehtTheme
  import SwiftUI
  import Testing

  @testable import SoyehtClient

  @MainActor @Test func escapeAndCommandPeriodGiveTheAnswerAndNoOtherKeyDoes() throws {
    var given = 0
    let view = EscapeKeyView { given += 1 }
    #expect(view.performKeyEquivalent(with: try chord("\u{1B}", [])))
    #expect(view.performKeyEquivalent(with: try chord(".", .command)))
    #expect(given == 2)

    for other in try [
      chord("\r", []), chord(" ", []), chord("\t", []), chord(".", []),
      chord("\u{1B}", .command), chord("\u{1B}", .option),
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
