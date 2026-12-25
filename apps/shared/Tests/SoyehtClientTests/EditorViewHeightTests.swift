#if os(macOS)
  import AppKit
  import Testing

  @testable import SoyehtClient

  /// The Mac code view with one page of a longer file in it, placed by what the editor places it
  /// with (`EditorTextLayout.place`). There is no window; AppKit lays the text out and sizes the
  /// view by itself.
  @MainActor private final class PagedView {
    static let row: CGFloat = 19
    static let margin: CGFloat = 10
    let scroll = NSScrollView(frame: NSRect(x: 0, y: 0, width: 400, height: 720))
    let textView = EditorKeyCommandTextView(usingTextLayoutManager: false)
    private let columns: Int?
    private(set) var first = 0
    private(set) var documentHeight: CGFloat = 0

    /// The last 2,000 lines of a file of 5,001, the page a scroll near its end loads.
    static func lastPage(wraps: Bool = false) -> PagedView {
      let view = PagedView(wraps: wraps)
      view.show(lines: 3_001..<5_001, of: 5_001)
      return view
    }

    init(wraps: Bool = false) {
      let font = NSFont.monospacedSystemFont(ofSize: 12, weight: .regular)
      let cell = ("0" as NSString).size(withAttributes: [.font: font]).width
      scroll.documentView = textView
      textView.textContainerInset = NSSize(width: Self.margin, height: Self.margin)
      columns =
        wraps
        ? EditorTextLayout.wrapColumns(
          textView, visibleWidth: scroll.contentSize.width, characterWidth: cell) : nil
      EditorTextLayout.configure(textView, wrapColumns: columns, characterWidth: cell)
      textView.typingAttributes = [
        .font: font,
        .paragraphStyle: EditorTextLayout.paragraphStyle(
          lineHeight: Self.row, characterWidth: cell, wraps: wraps),
      ]
    }

    func show(lines: Range<Int>, of total: UInt32) {
      // Every third line is long: with soft wrap it takes more than one row.
      let text = lines.map { number in
        "line \(number + 1)" + (number % 3 == 0 ? String(repeating: " and more", count: 12) : "")
      }
      show(text.joined(separator: "\n"), from: lines.lowerBound, of: total)
    }

    /// The editor places a page before and after its text replaces the text on screen.
    func show(_ text: String, from line: Int, of total: UInt32) {
      first = line
      place(of: total)
      textView.textStorage?.setAttributedString(
        NSAttributedString(string: text, attributes: textView.typingAttributes))
      place(of: total)
    }

    private func place(of total: UInt32) {
      let rows = EditorWrapLayout(text: textView.string, columns: columns)
        .documentRows(totalLines: total)
      documentHeight = EditorTextLayout.documentHeight(
        rows: rows, lineHeight: Self.row, margin: Self.margin)
      EditorTextLayout.place(
        textView, below: UInt32(first), lineHeight: Self.row, margin: Self.margin,
        visible: scroll.contentSize, documentHeight: documentHeight)
    }

    /// What the editor does when its visible part gets another size, also while an edit waits for
    /// the engine's answer. An update then keeps the text and does not size the view.
    func fit() {
      EditorTextLayout.fit(textView, visible: scroll.contentSize, documentHeight: documentHeight)
    }

    /// First a part, as a draw lays out what it shows, then the rest, as AppKit does by itself.
    func layOutAll() throws {
      let layout = try #require(textView.layoutManager)
      let container = try #require(textView.textContainer)
      let part = NSRange(location: 0, length: textView.string.utf16.count / 2)
      layout.ensureLayout(forCharacterRange: part)
      layout.ensureLayout(for: container)
    }

    func type(_ text: String) throws {
      let plan = try #require(
        EditorEditing.insertionPlan(
          text: textView.string, viewportStartLine: UInt32(first),
          ranges: [textView.selectedRange()], inserted: text, language: .plain_text))
      EditorTextLayout.apply(plan, to: textView, attributes: [:])
    }

    /// Puts the scroll bar's knob at `place` of its way, as a drag does.
    func dragKnob(to place: CGFloat) {
      let way = textView.frame.height - scroll.contentView.bounds.height
      scroll.contentView.scroll(to: NSPoint(x: 0, y: place * way))
    }

    /// The row of the document at the top of the view, or nil when no text is in view.
    func rowInView() throws -> Int? {
      let shown = scroll.contentView.bounds
      let above = textView.textContainerOrigin.y
      let layout = try #require(textView.layoutManager)
      let container = try #require(textView.textContainer)
      let text = layout.usedRect(for: container)
      guard shown.minY < above + text.maxY, shown.maxY > above + text.minY else { return nil }
      return Int((shown.minY - Self.margin) / Self.row)
    }

    /// Whether the last character of the text is in view, top and bottom.
    func endIsInView() throws -> Bool {
      let layout = try #require(textView.layoutManager)
      let end = NSRange(location: textView.string.utf16.count - 1, length: 1)
      let container = try #require(textView.textContainer)
      let glyph = layout.boundingRect(
        forGlyphRange: layout.glyphRange(forCharacterRange: end, actualCharacterRange: nil),
        in: container)
      let shown = scroll.contentView.bounds
      let top = glyph.minY + textView.textContainerOrigin.y
      return top >= shown.minY && top + glyph.height <= shown.maxY
    }
  }

  /// Passes without the resize rule too (`setConstrainedFrameSize`): in a new view `place` makes
  /// AppKit lay out all the text at once, and nothing is left to make the view grow later.
  @MainActor @Test(arguments: [false, true])
  func aPageAtTheEndOfTheFileMakesTheViewNoTallerThanTheFile(wraps: Bool) throws {
    let view = PagedView.lastPage(wraps: wraps)
    #expect(view.textView.frame.height == view.documentHeight)
    try view.layOutAll()
    #expect(view.textView.frame.height == view.documentHeight)
  }

  /// The knob is still held when the page arrives. Letting go of it, like the next movement, puts
  /// the view where the knob stands in the height the view has by then. Passes without the resize
  /// rule too, for the same reason as the test above.
  @MainActor @Test func aDragOfTheScrollBarEndsAtTheLineItPointsTo() throws {
    let view = PagedView.lastPage()
    view.dragKnob(to: 0.78)
    try view.layOutAll()
    view.dragKnob(to: 0.78)
    let row = try #require(try view.rowInView(), "no text in view")
    #expect((3_860...3_880).contains(row))
    view.dragKnob(to: 1)
    #expect(try view.endIsInView())
  }

  /// A click that jumps far down a long file: the page it brings ends before the file does.
  @MainActor @Test func theKnobStaysWhereAJumpInTheFileLeftIt() throws {
    let view = PagedView()
    view.show(lines: 0..<2_000, of: 20_001)
    view.dragKnob(to: 0.84)
    let row = Int((view.scroll.contentView.bounds.minY - PagedView.margin) / PagedView.row)
    view.show(lines: (row - 500)..<(row + 1_500), of: 20_001)
    try view.layOutAll()
    #expect(view.textView.frame.height == view.documentHeight)
    view.dragKnob(to: 0.84)
    #expect(try view.rowInView() == row)
  }

  /// Passes without the resize rule too: it guards that the height of the last file is not kept.
  @MainActor @Test func aPageThatFollowsAnotherHasTheHeightOfItsOwnFile() throws {
    let view = PagedView.lastPage()
    try view.layOutAll()
    view.show(lines: 0..<1_200, of: 1_200)
    #expect(view.textView.frame.height == view.documentHeight)
    view.show(lines: 1_100..<1_200, of: 1_200)
    try view.layOutAll()
    #expect(view.textView.frame.height == view.documentHeight)
  }

  /// The engine has not answered, so the page still counts the lines of before the Return.
  @MainActor @Test(arguments: [false, true])
  func aReturnAtTheEndOfTheFileHasRoomBeforeTheEngineAnswers(wraps: Bool) throws {
    let view = PagedView.lastPage(wraps: wraps)
    EditorTextLayout.select(
      [NSRange(location: view.textView.string.utf16.count, length: 0)], in: view.textView)
    let before = view.textView.string
    let withARowMore = view.documentHeight + PagedView.row
    try view.type("\n")
    #expect(view.textView.frame.height == withARowMore)
    view.fit()
    #expect(view.textView.frame.height == withARowMore)
    try view.type("A")
    view.fit()
    #expect(view.textView.string == before + "\nA")
    #expect(view.textView.selectedRange().location == view.textView.string.utf16.count)
    #expect(view.textView.frame.height == withARowMore)
    #expect(try view.endIsInView())
  }

  /// AppKit starts a row at separators the engine does not count as the end of a line.
  @MainActor @Test func textWithMoreRowsThanTheEngineCountsCanBeReadToItsEnd() throws {
    let view = PagedView()
    view.show(Array(repeating: "row", count: 200).joined(separator: "\r"), from: 0, of: 1)
    try view.layOutAll()
    view.fit()
    #expect(view.textView.frame.height == 2 * PagedView.margin + 200 * PagedView.row)
    view.dragKnob(to: 1)
    #expect(try view.endIsInView())
  }
#endif
