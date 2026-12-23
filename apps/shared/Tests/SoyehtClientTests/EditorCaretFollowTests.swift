import Foundation
import SoyehtProtocol
import Testing

@testable import SoyehtClient

private func document(_ path: String, _ language: EditorLanguage) -> FileDocument {
  FileDocument(
    fileId: "file-1", paneId: "pane-1", workspaceId: "workspace-1", path: path,
    language: language, revision: "1", diskRevision: "1", lineCount: 1, byteCount: "1",
    dirty: false, conflicted: false, watching: true)
}

@MainActor private final class Choices: ClientPreferenceStore {
  private var values: [String: Bool] = [:]
  func bool(forKey key: String) -> Bool { values[key] ?? false }
  func storedBool(forKey key: String) -> Bool? { values[key] }
  func set(_ value: Bool, forKey key: String) { values[key] = value }
  func integer(forKey key: String) -> Int? { nil }
  func set(_ value: Int, forKey key: String) {}
}

@Test func proseWrapsByDefaultAndCodeScrolls() {
  #expect(EditorWrapLayout.wrapsByDefault(document("README.md", .markdown)))
  #expect(EditorWrapLayout.wrapsByDefault(document("notes/Today.TXT", .plain_text)))
  #expect(!EditorWrapLayout.wrapsByDefault(document("src/main.rs", .rust)))
  // Plain text also covers the code the highlighter does not know.
  #expect(!EditorWrapLayout.wrapsByDefault(document("main.go", .plain_text)))
  #expect(!EditorWrapLayout.wrapsByDefault(document("Makefile", .plain_text)))
}

@MainActor @Test func theSoftWrapChoiceWinsOverTheDefaultOnceMade() {
  let store = Choices()
  let preferences = EditorInputPreferences(preferences: store)
  let prose = document("README.md", .markdown)
  let code = document("main.swift", .swift)
  #expect(preferences.softWraps(prose) && !preferences.softWraps(code))
  preferences.editorShows(prose)
  #expect(preferences.softWrap, "the menu shows what the editor does")
  preferences.editorShows(code)
  #expect(!preferences.softWrap)

  preferences.setSoftWrap(false)
  #expect(!preferences.softWraps(prose))
  let reopened = EditorInputPreferences(preferences: store)
  #expect(!reopened.softWraps(prose) && !reopened.softWraps(code))
  reopened.setSoftWrap(true)
  #expect(reopened.softWraps(prose) && reopened.softWraps(code) && reopened.softWrap)
}

#if os(macOS)
  import AppKit

  /// The code view as the Mac editor builds it: TextKit 1 in a scroll view.
  @MainActor private struct Editor {
    let scroll = NSScrollView(frame: NSRect(x: 0, y: 0, width: 300, height: 200))
    let textView = NSTextView(usingTextLayoutManager: false)
    private let font = NSFont.monospacedSystemFont(ofSize: 13, weight: .regular)

    init(_ text: String, wraps: Bool = false) {
      scroll.documentView = textView
      textView.textContainerInset = NSSize(width: 10, height: 10)
      let cell = ("0" as NSString).size(withAttributes: [.font: font]).width
      let columns =
        wraps
        ? EditorTextLayout.wrapColumns(
          textView, visibleWidth: scroll.contentSize.width, characterWidth: cell)
        : nil
      EditorTextLayout.configure(textView, wrapColumns: columns, characterWidth: cell)
      textView.typingAttributes = [
        .font: font,
        .paragraphStyle: EditorTextLayout.paragraphStyle(
          lineHeight: 20, characterWidth: cell, wraps: wraps),
      ]
      render(text)
    }

    /// What the editor does with a page, also when the engine echoes an edit.
    func render(_ text: String) {
      let selections = textView.selectedRanges
      textView.textStorage?.setAttributedString(
        NSAttributedString(string: text, attributes: textView.typingAttributes))
      EditorTextLayout.fit(textView, visible: scroll.contentSize, documentHeight: 200)
      textView.selectedRanges = selections
    }

    func type(_ text: String, at offset: Int? = nil) throws {
      let caret = NSRange(location: offset ?? textView.selectedRange().location, length: 0)
      let plan = try #require(
        EditorEditing.insertionPlan(
          text: textView.string, viewportStartLine: 0, ranges: [caret], inserted: text,
          language: .plain_text))
      EditorTextLayout.apply(plan, to: textView)
    }

    func caretIsVisible() throws -> Bool {
      let layout = try #require(textView.layoutManager)
      let container = try #require(textView.textContainer)
      layout.ensureLayout(for: container)
      let offset = textView.selectedRange().location
      let before = layout.glyphRange(
        forCharacterRange: NSRange(location: offset - 1, length: 1), actualCharacterRange: nil)
      let glyph = layout.boundingRect(forGlyphRange: before, in: container)
      let caret = NSPoint(
        x: glyph.maxX + textView.textContainerOrigin.x,
        y: glyph.midY + textView.textContainerOrigin.y)
      return scroll.contentView.bounds.insetBy(dx: -1, dy: 0).contains(caret)
    }
  }

  private let words = String(repeating: "one two three four five ", count: 6)

  @MainActor @Test func typingPastTheRightEdgeScrollsSidewaysToTheCaret() throws {
    let editor = Editor("")
    for character in words {
      try editor.type(String(character))
      #expect(try editor.caretIsVisible())
    }
    #expect(editor.scroll.contentView.bounds.minX > 0)
    // The engine answers with the same text; the view stays where the caret is.
    editor.render(editor.textView.string)
    #expect(try editor.caretIsVisible())
  }

  /// The Markdown preview opening takes half of the editor's width.
  @MainActor @Test func typingAfterTheViewNarrowsScrollsToTheCaret() throws {
    let editor = Editor(words)
    editor.scroll.setFrameSize(NSSize(width: 150, height: 200))
    EditorTextLayout.fit(
      editor.textView, visible: editor.scroll.contentSize, documentHeight: 200)
    try editor.type("six", at: words.utf16.count)
    #expect(try editor.caretIsVisible())
  }

  @MainActor @Test func typingOutOfViewScrollsDownToTheCaret() throws {
    let lines = Array(repeating: "line", count: 40).joined(separator: "\n")
    let editor = Editor(lines)
    try editor.type("x", at: lines.utf16.count)
    #expect(editor.scroll.contentView.bounds.minY > 0)
    #expect(try editor.caretIsVisible())
  }

  @MainActor @Test func aWrappedLineKeepsTheCaretInViewWithoutScrollingSideways() throws {
    let editor = Editor("", wraps: true)
    try editor.type(words)
    #expect(try editor.caretIsVisible())
    #expect(editor.scroll.contentView.bounds.minX == 0)
  }

  /// Vim motions set the selection themselves; the view follows them too.
  @MainActor @Test func aSelectionTheEditorSetsIsBroughtIntoView() throws {
    let editor = Editor(words)
    EditorTextLayout.select(
      [NSRange(location: words.utf16.count, length: 0)], in: editor.textView)
    #expect(try editor.caretIsVisible())
  }
#endif
