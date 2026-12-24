#if os(macOS)
  import AppKit
  import SoyehtTheme
  import SwiftUI
  import Testing

  @testable import SoyehtClient

  /// The code view as the Mac editor builds it: TextKit 1 in a scroll view.
  @MainActor private struct Editor {
    let scroll: NSScrollView
    let textView = NSTextView(usingTextLayoutManager: false)
    /// The font size, the ink and the line height the Mac's code view draws a page with.
    let look: [NSAttributedString.Key: Any]
    static let lineHeight = CGFloat(PaneLayoutContentMetrics.editorLineHeight)

    init(_ text: String, wraps: Bool = false, width: CGFloat = 300) {
      scroll = NSScrollView(frame: NSRect(x: 0, y: 0, width: width, height: 200))
      scroll.documentView = textView
      textView.textContainerInset = NSSize(width: 10, height: 10)
      let font = NSFont.monospacedSystemFont(
        ofSize: PaneLayoutContentMetrics.editorFontPointSize, weight: .regular)
      let cell = ("0" as NSString).size(withAttributes: [.font: font]).width
      let columns =
        wraps
        ? EditorTextLayout.wrapColumns(
          textView, visibleWidth: scroll.contentSize.width, characterWidth: cell)
        : nil
      EditorTextLayout.configure(textView, wrapColumns: columns, characterWidth: cell)
      look = [
        .font: font, .foregroundColor: NSColor(SoyehtThemeColors.ink),
        .paragraphStyle: EditorTextLayout.paragraphStyle(
          lineHeight: Self.lineHeight, characterWidth: cell, wraps: wraps),
      ]
      textView.typingAttributes = look
      render(text)
    }

    /// What the editor does with a page, also when the engine echoes an edit.
    func render(_ text: String) {
      let selections = textView.selectedRanges
      textView.textStorage?.setAttributedString(
        NSAttributedString(string: text, attributes: look))
      fit()
      textView.selectedRanges = selections
    }

    func fit() {
      var height =
        Self.lineHeight * CGFloat(textView.string.components(separatedBy: "\n").count) + 20
      if textView.textContainer?.widthTracksTextView == false, let layout = textView.layoutManager,
        let container = textView.textContainer
      {
        layout.ensureLayout(for: container)
        height = max(height, layout.usedRect(for: container).height + 20)
      }
      EditorTextLayout.fit(textView, visible: scroll.contentSize, documentHeight: height)
    }

    func type(_ text: String, at offset: Int? = nil) throws {
      let caret = NSRange(location: offset ?? textView.selectedRange().location, length: 0)
      let plan = try #require(
        EditorEditing.insertionPlan(
          text: textView.string, viewportStartLine: 0, ranges: [caret], inserted: text,
          language: .plain_text))
      EditorTextLayout.apply(plan, to: textView, attributes: look)
    }

    /// Whether the whole text has the font, the colour and the line height of a page.
    var looksLikeAPage: Bool {
      var range = NSRange()
      let shown = textView.textStorage?.attributes(at: 0, effectiveRange: &range) ?? [:]
      return range.length == textView.string.utf16.count
        && NSDictionary(dictionary: shown).isEqual(to: look)
    }

    /// Whether a caret at `offset`, by default the selection's start, is on screen.
    func caretIsVisible(at offset: Int? = nil) throws -> Bool {
      let layout = try #require(textView.layoutManager)
      let container = try #require(textView.textContainer)
      layout.ensureLayout(for: container)
      let offset = offset ?? textView.selectedRange().location
      // A caret stands after the character before it, or at the start of its line: a newline's
      // own rectangle runs to the container's edge.
      let text = textView.string as NSString
      let startsLine = offset < text.length && (offset == 0 || text.character(at: offset - 1) == 10)
      let beside = layout.glyphRange(
        forCharacterRange: NSRange(location: startsLine ? offset : offset - 1, length: 1),
        actualCharacterRange: nil)
      let glyph = layout.boundingRect(forGlyphRange: beside, in: container)
      let caret = NSPoint(
        x: (startsLine ? glyph.minX : glyph.maxX) + textView.textContainerOrigin.x,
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

  /// What the measurement fixture does after its keys, so that its screenshot shows the lines
  /// from their start.
  @MainActor @Test func theCaretBackAtTheLineStartBringsThePageBackToItsLeftEdge() throws {
    let editor = Editor("// line 000000\n// line 000001", width: 900)
    for key in 0..<240 {
      try editor.type(key.isMultiple(of: 2) ? "x" : "y", at: 14 + key)
    }
    let scrolled = editor.scroll.contentView.bounds.origin
    #expect(scrolled.x > 0)
    // A caret already in view moves nothing.
    EditorTextLayout.select([NSRange(location: 240, length: 0)], in: editor.textView)
    #expect(editor.scroll.contentView.bounds.origin == scrolled)
    EditorTextLayout.select([NSRange(location: 0, length: 0)], in: editor.textView)
    #expect(editor.scroll.contentView.bounds.minX == 0)
  }

  /// What is typed is on screen before the engine has it. In an empty file, and after all of the
  /// text is deleted, it has no text beside it to look like.
  @MainActor @Test(arguments: ["", "old text"])
  func typedTextLooksLikeAPageBeforeTheEngineHasIt(old: String) throws {
    let editor = Editor(old)
    let all = NSRange(location: 0, length: old.utf16.count)
    EditorTextLayout.apply(
      EditorInputPlan(
        replacements: [EditorLocalReplacement(range: all, text: "")],
        selections: [NSRange(location: 0, length: 0)], edits: []),
      to: editor.textView, attributes: editor.look)
    #expect(editor.textView.string.isEmpty)
    try editor.type("x")
    #expect(editor.looksLikeAPage)
    // The page the engine answers with changes nothing on screen.
    let typed = NSAttributedString(attributedString: editor.textView.attributedString())
    editor.render("x")
    #expect(editor.textView.attributedString() == typed)

    for _ in 0..<24 { try editor.type("\n") }
    #expect(editor.looksLikeAPage)
    // The gutter gives each line this height.
    let layout = try #require(editor.textView.layoutManager)
    let container = try #require(editor.textView.textContainer)
    layout.ensureLayout(for: container)
    #expect(layout.usedRect(for: container).height == 25 * Editor.lineHeight)
  }

  /// The Markdown preview opening takes half of the editor's width.
  @MainActor @Test func typingAfterTheViewNarrowsScrollsToTheCaret() throws {
    let editor = Editor(words)
    editor.scroll.setFrameSize(NSSize(width: 150, height: 200))
    editor.fit()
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
    // One line that wraps to more rows than the view holds.
    let long = String(repeating: words, count: 4)
    let editor = Editor(long, wraps: true)
    try editor.type("x", at: long.utf16.count)
    #expect(try editor.caretIsVisible())
    #expect(editor.scroll.contentView.bounds.minY > 0)
    #expect(editor.scroll.contentView.bounds.minX == 0)
  }

  /// A Vim visual selection taller than the view follows the end the motion drags.
  @MainActor @Test func theDraggedEndOfASelectionIsBroughtIntoView() throws {
    let lines = Array(repeating: "line", count: 60).joined(separator: "\n")
    let editor = Editor(lines)
    let middle = lines.utf16.count / 2
    func select(_ from: Int, _ to: Int) {
      EditorTextLayout.select([NSRange(location: from, length: to - from)], in: editor.textView)
    }
    select(middle, middle)
    select(middle, lines.utf16.count)
    #expect(try editor.caretIsVisible(at: lines.utf16.count))
    select(0, middle + 1)
    #expect(try editor.caretIsVisible(at: 0))
    select(10, middle + 1)
    #expect(try editor.caretIsVisible(at: 10))
  }

  /// Vim motions set the selection themselves; the view follows them too.
  @MainActor @Test func aSelectionTheEditorSetsIsBroughtIntoView() throws {
    let editor = Editor(words)
    EditorTextLayout.select(
      [NSRange(location: words.utf16.count, length: 0)], in: editor.textView)
    #expect(try editor.caretIsVisible())
  }
#endif
