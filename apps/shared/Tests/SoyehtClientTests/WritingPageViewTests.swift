#if os(macOS)
  import AppKit
  import SoyehtProtocol
  import SwiftUI
  import Testing

  @testable import SoyehtClient

  // The page of a writing pane at its place in the document: what the person reads stays where it
  // is when the page around it changes.

  /// The text view of a writing pane in its scroll view, without a window.
  @MainActor private struct Sheet {
    let scroll = NSScrollView(frame: NSRect(x: 0, y: 0, width: 400, height: 300))
    let textView = NSTextView(usingTextLayoutManager: false)
    let page: WritingPageView
    let lines: [String]

    init(_ lines: [String]) {
      self.lines = lines
      scroll.scrollerStyle = .overlay
      scroll.hasVerticalScroller = true
      textView.isVerticallyResizable = true
      textView.isHorizontallyResizable = false
      textView.maxSize = NSSize(width: CGFloat.infinity, height: .greatestFiniteMagnitude)
      textView.textContainer?.widthTracksTextView = true
      textView.textContainerInset = NSSize(width: 0, height: 58)
      page = WritingPageView(holding: textView, in: scroll, followsWidth: true)
    }

    func show(from: UInt32, landing: NSRange? = nil) {
      let to = min(from + 2_000, UInt32(lines.count))
      var viewport = largeFilePage(total: UInt32(lines.count), from: from)
      viewport.toLine = to
      viewport.lines = (from..<to).map {
        EditorLine(line: $0, text: lines[Int($0)], highlights: [])
      }
      page.replaceText(with: viewport, landing: landing) {
        textView.string = EditorEditing.viewportText(viewport.lines)
      }
    }

    var y: CGFloat { scroll.contentView.bounds.minY }

    /// How far down the scroll bar is, from 0 to 1.
    var bar: CGFloat { y / (page.frame.height - scroll.contentView.bounds.height) }

    func scroll(to y: CGFloat) {
      scroll.contentView.scroll(to: NSPoint(x: 0, y: y))
      scroll.reflectScrolledClipView(scroll.contentView)
    }

    /// Scrolls until `line`, which is loaded, is the first on screen.
    func scroll(toLine line: UInt32) {
      while page.visibleLines.from < line { scroll(to: y + 7) }
      while page.visibleLines.from > line { scroll(to: y - 7) }
    }

    /// The text of the first line on screen, and where on screen it begins.
    func top() throws -> (text: String, y: CGFloat) {
      let layout = try #require(textView.layoutManager)
      let container = try #require(textView.textContainer)
      let inText = page.visibleText.minY - textView.textContainerOrigin.y
      let glyph = layout.glyphIndex(for: NSPoint(x: 0, y: inText), in: container)
      let text = textView.string as NSString
      let character = layout.characterIndexForGlyph(at: glyph)
      let line = text.lineRange(for: NSRange(location: character, length: 0))
      let start = layout.glyphIndexForCharacter(at: line.location)
      let rect = layout.lineFragmentRect(forGlyphAt: start, effectiveRange: nil)
      return (text.substring(with: line), rect.minY - inText)
    }
  }

  /// Lines that wrap: long ones first, so that every page has another average.
  private func uneven(_ count: Int) -> [String] {
    (0..<count).map { line in
      let words = line < 1_300 ? line % 40 : line % 7
      return "line \(line)" + String(repeating: " and some words", count: words)
    }
  }

  @MainActor @Test func theLineAtTheTopStaysOnScreenWhenThePageIsAnother() throws {
    let sheet = Sheet(uneven(6_000))
    sheet.show(from: 0)
    sheet.scroll(toLine: 1_600)
    let (before, height) = (try sheet.top(), sheet.page.frame.height)
    #expect(before.text.hasPrefix("line 1600"))

    sheet.show(from: 1_100)
    #expect(abs(sheet.page.frame.height - height) > 1_000, "the average is another")
    let after = try sheet.top()
    #expect(after.text == before.text)
    #expect(abs(after.y - before.y) < 0.6)

    // Back up again, over the page that is above.
    sheet.scroll(toLine: 1_250)
    let up = try sheet.top()
    sheet.show(from: 0)
    #expect(try sheet.top().text == up.text)
    #expect(abs(try sheet.top().y - up.y) < 0.6)
  }

  @MainActor @Test func theLineAtTheTopStaysOnScreenWhenThePaneHasAnotherWidth() throws {
    let sheet = Sheet(uneven(6_000))
    sheet.show(from: 1_000)
    sheet.scroll(toLine: 1_500)
    let before = try sheet.top()
    sheet.scroll.setFrameSize(NSSize(width: 260, height: 300))
    #expect(sheet.textView.frame.width == sheet.scroll.contentView.bounds.width)
    #expect(try sheet.top().text == before.text)
  }

  /// The page is read again after each key. It has the same lines but for the one typed, and the
  /// scroll bar must not follow its new average.
  @MainActor @Test func theScrollBarStaysWhileThePersonTypes() throws {
    let sheet = Sheet(uneven(6_000))
    sheet.show(from: 1_100)
    sheet.scroll(toLine: 1_600)
    let (y, bar) = (sheet.y, sheet.bar)
    for key in 1...30 {
      var lines = sheet.lines
      lines[1_610] += String(repeating: " typed", count: key)
      let viewport = Array(lines[1_100..<3_100]).joined(separator: "\n")
      sheet.page.replaceText { sheet.textView.string = viewport }
      sheet.show(from: 1_100)
      #expect(sheet.y == y)
      #expect(abs(sheet.bar - bar) < 0.000_5)
    }
  }

  /// The lines are not loaded where the person dragged the scroll bar to: the view says which they
  /// are, and shows the first of them once their page came.
  @MainActor @Test func aPlaceWithoutLinesShowsThemWhenTheirPageComes() throws {
    let sheet = Sheet(uneven(6_000))
    sheet.show(from: 0)
    sheet.scroll(to: (sheet.page.frame.height - 300) * 0.8)
    let line = sheet.page.visibleLines.from
    #expect(line > 4_000 && line < 5_400)
    sheet.show(from: line - 500)
    // The scroll view may stop a part of a point above the line.
    sheet.scroll(to: sheet.y + 1)
    #expect(sheet.page.visibleLines.from == line)
    #expect(try sheet.top().text.hasPrefix("line \(line)"))
  }

  @MainActor @Test func aJumpIsBroughtOnScreen() throws {
    let sheet = Sheet(uneven(6_000))
    sheet.show(from: 0)
    let start = uneven(6_000)[4_000..<4_500].joined(separator: "\n").utf16.count + 1
    sheet.show(from: 4_000, landing: NSRange(location: start, length: 0))
    let visible = sheet.page.visibleLines
    #expect(visible.from <= 4_500 && visible.from + visible.count > 4_500)
  }

  /// The pane is drawn before it has a size.
  @MainActor @Test func aPageDrawnBeforeThePaneHasASizeStartsWhereItWillBe() throws {
    let sheet = Sheet(uneven(6_000))
    sheet.scroll.setFrameSize(.zero)
    sheet.show(from: 2_000)
    sheet.scroll.setFrameSize(NSSize(width: 400, height: 300))
    #expect(try sheet.top().text.hasPrefix("line 2000"))
  }

  /// How far the scroll bar moves by itself when a page of a long screenplay comes: the number in
  /// the pull request.
  @MainActor @Test func theScrollBarOfALongScreenplayMovesLittle() throws {
    let elements = [
      ".INT. DEPOT - NIGHT", "", "Rain on the tin roof. ANA reads the notes, one at a time.", "",
      "ANA", "We kept every one of them, and nobody ever came to ask.", "",
      "She folds the paper and puts it back in the box with the others. The lamp goes out.", "",
      "BRUNO", "(low)", "Not nobody.", "",
    ]
    // Dialogue scenes and scenes of action take turns, so the pages are not alike.
    let lines = (0..<6_000).map { line in
      let element = elements[line % elements.count]
      return element.count > 60 && (line / 700).isMultiple(of: 2)
        ? element + " " + element : element
    }
    let sheet = Sheet(lines)
    sheet.show(from: 0)
    var moved: CGFloat = 0
    for from: UInt32 in [1_100, 2_200, 3_300, 4_000] {
      sheet.scroll(toLine: from + 500)
      let bar = sheet.bar
      sheet.show(from: from)
      moved = max(moved, abs(sheet.bar - bar))
    }
    print("scroll bar of a 6,000-line screenplay moves at most \(moved * 100) % per page")
    #expect(moved < 0.03)
  }

  // MARK: Drawing what a key changed

  /// Prose with looks like those a writing pane gives it.
  @MainActor private func prose(_ projection: WritingMarkdownProjection) -> NSAttributedString {
    let paragraph = NSMutableParagraphStyle()
    paragraph.minimumLineHeight = 31
    paragraph.maximumLineHeight = 31
    paragraph.paragraphSpacing = 10
    let text = NSMutableAttributedString(
      string: projection.text,
      attributes: [
        .font: NSFont.systemFont(ofSize: 17), .paragraphStyle: paragraph,
        // Made anew at each key, as the pane does: two of them have to be equal.
        .foregroundColor: NSColor(SoyehtThemeColors.ink),
      ])
    for line in projection.lines {
      if case .heading = line.kind {
        text.addAttribute(.font, value: NSFont.boldSystemFont(ofSize: 28), range: line.range)
      }
    }
    for span in projection.spans {
      text.addAttribute(
        .font, value: NSFont.boldSystemFont(ofSize: 17),
        range: NSRange(location: span.location, length: span.length))
    }
    return text
  }

  extension Sheet {
    /// Draws the prose of `lines` as a writing pane does: `active` is the line of the caret, where
    /// the marks of the format show.
    fileprivate func draw(_ lines: [String], active: UInt32) {
      page.replaceText {
        page.show(
          lines.joined(separator: "\n"), firstLine: 0, activeLine: active
        ) { prose($0) }
      }
    }

    /// The same with all of the text put in at once.
    fileprivate func drawWhole(_ lines: [String], active: UInt32) {
      let projection = WritingMarkdownProjection.render(
        source: lines.joined(separator: "\n"), activeLine: active)
      page.replaceText { textView.textStorage?.setAttributedString(prose(projection)) }
    }
  }

  private func proseLines(_ count: Int) -> [String] {
    (0..<count).map { line in
      switch line % 40 {
      case 0: "# Part \(line / 40)"
      case let place where place.isMultiple(of: 2):
        "Rain on the tin roof all night, and **nobody** came to ask what line \(line) meant."
      default: ""
      }
    }
  }

  /// What each drawing puts into the text, and what of the old text it takes the place of.
  private final class DrawnRanges: NSObject, NSTextStorageDelegate {
    var ranges: [(put: NSRange, taken: NSRange)] = []
    func textStorage(
      _ storage: NSTextStorage, didProcessEditing mask: NSTextStorageEditActions,
      range: NSRange, changeInLength delta: Int
    ) {
      ranges.append((range, NSRange(location: range.location, length: range.length - delta)))
    }
  }

  /// Whether no character of `text` lies on both sides of an end of `range`.
  private func isWhole(_ range: NSRange, in text: String) -> Bool {
    let text = text as NSString
    return [range.location, NSMaxRange(range)].allSatisfy {
      $0 == text.length || text.rangeOfComposedCharacterSequence(at: $0).location == $0
    }
  }

  @MainActor @Test func aKeyChangesOnlyItsOwnPartOfThePage() throws {
    let (kept, whole) = (Sheet([]), Sheet([]))
    let storage = try #require(kept.textView.textStorage)
    let expected = try #require(whole.textView.textStorage)
    var lines = proseLines(400)
    kept.draw(lines, active: 200)
    let changes = DrawnRanges()
    storage.delegate = changes
    let steps: [(line: Int, text: String, most: Int)] = [
      (200, "# Part of a **night**", 400), (200, "# Part of a **night", 400),
      (201, "a line where none was", 400), (201, "", 400),
      // The letters stay and what they look like does not.
      (202, lines[202], 400),
      // Every line after it is code from now on.
      (10, "```", 40_000), (10, "", 40_000),
    ]
    for step in steps {
      lines[step.line] = step.text
      changes.ranges = []
      kept.draw(lines, active: UInt32(step.line))
      whole.drawWhole(lines, active: UInt32(step.line))
      // Not the text as it was given: AppKit gives a sign that a font lacks another one.
      #expect(storage.isEqual(to: expected))
      #expect(changes.ranges.allSatisfy { $0.put.length <= step.most })
      #expect(kept.textView.frame.height == whole.textView.frame.height)
    }
    // The same text again changes nothing.
    changes.ranges = []
    kept.draw(lines, active: 10)
    #expect(changes.ranges.isEmpty)
    // What the text view got from elsewhere does not stay.
    kept.textView.string = "another text"
    kept.draw(lines, active: 10)
    #expect(storage.isEqual(to: expected))
    // Nor do the looks of another font.
    let source = lines.joined(separator: "\n")
    kept.page.replaceText {
      kept.page.show(source, firstLine: 0, activeLine: 10, anew: true) { look($0.text) }
    }
    let projection = WritingMarkdownProjection.render(source: source, activeLine: 10)
    whole.page.replaceText { expected.setAttributedString(look(projection.text)) }
    #expect(storage.isEqual(to: expected))
  }

  /// A text of one look, and of another in `bold`.
  @MainActor private func look(_ text: String, bold: NSRange? = nil) -> NSAttributedString {
    let look = NSMutableAttributedString(
      string: text, attributes: [.font: NSFont.systemFont(ofSize: 17)])
    if let bold { look.addAttribute(.font, value: NSFont.boldSystemFont(ofSize: 28), range: bold) }
    return look
  }

  /// Whatever changed, the text view has what it would have if all of the text were put in, and no
  /// character was cut on the way.
  @MainActor @Test func aChangeAtTheEdgesOfATextIsDrawnInFull() throws {
    let second = NSRange(location: 1, length: 1)
    let third = NSRange(location: 2, length: 1)
    var changes: [(old: NSAttributedString, new: NSAttributedString)] = [
      // A letter put between equal ones, which look otherwise.
      (look("aaa", bold: second), look("aaaa", bold: third)),
      (look("aaa", bold: second), look("aaaa", bold: second)),
      (look("aaa", bold: second), look("aaa", bold: third)),
    ]
    for texts in differences { changes.append((look(texts.old), look(texts.new))) }
    for change in changes {
      let (kept, whole) = (Sheet([]), Sheet([]))
      kept.page.replaceText { kept.page.put(change.old, inPlaceOf: NSRange()) }
      let edits = DrawnRanges()
      kept.textView.textStorage?.delegate = edits
      kept.page.replaceText {
        kept.page.put(change.new, inPlaceOf: NSRange(location: 0, length: change.old.length))
      }
      #expect(edits.ranges.isEmpty == change.old.isEqual(to: change.new))
      for edit in edits.ranges {
        #expect(isWhole(edit.put, in: change.new.string), "\(change.new.string) \(edit)")
        #expect(isWhole(edit.taken, in: change.old.string), "\(change.old.string) \(edit)")
      }
      whole.page.replaceText { whole.textView.textStorage?.setAttributedString(change.new) }
      let storage = try #require(whole.textView.textStorage)
      #expect(kept.textView.string == change.new.string)
      #expect(kept.textView.textStorage?.isEqual(to: storage) == true, "\(change.new.string)")
      #expect(kept.textView.frame.height == whole.textView.frame.height)
    }
  }

  /// How long a key in the middle of a full page of prose takes to be drawn: the numbers in the
  /// pull request. No clock decides here, on a machine that does other work. It keeps the main
  /// actor for all of its time, so it runs only when it is asked for.
  @MainActor
  @Test(
    .enabled(if: ProcessInfo.processInfo.environment["SOYEHT_MEASURE_DRAWING"] != nil))
  func aKeyIsDrawnInAFullPageOfProse() {
    let clock = ContinuousClock()
    func measure(_ name: String, _ draw: (Sheet, [String]) -> Void) {
      let sheet = Sheet([])
      var lines = proseLines(2_000)
      draw(sheet, lines)
      sheet.scroll(to: sheet.page.frame.height / 2)
      let times: [Double] = (0..<200).map { key in
        lines[1_002] += key.isMultiple(of: 6) ? " " : "x"
        return clock.measure { draw(sheet, lines) } / .milliseconds(1)
      }.sorted()
      #expect(sheet.textView.string.contains("xxxxx"))
      let numbers = String(format: "median %.2f ms, 95th %.2f ms", times[100], times[190])
      print("a key in 2,000 lines of prose, \(name): \(numbers)")
    }
    measure("only the change drawn") { $0.draw($1, active: 1_002) }
    measure("the whole page drawn") { $0.drawWhole($1, active: 1_002) }
  }

  // MARK: Text being composed

  @MainActor @Test func theEndOfACompositionIsTold() {
    let textView = HostFileTextView(usingTextLayoutManager: false)
    textView.string = "abc"
    var composed = 0
    textView.onComposed = { composed += 1 }
    textView.setSelectedRange(NSRange(location: 1, length: 0))
    let none = NSRange(location: NSNotFound, length: 0)
    textView.setMarkedText(
      "´", selectedRange: NSRange(location: 1, length: 0), replacementRange: none)
    #expect(textView.hasMarkedText())
    #expect(composed == 0)
    textView.insertText("é", replacementRange: none)
    #expect(!textView.hasMarkedText())
    #expect(composed == 1)
  }

  @MainActor @Test func noTextIsComposedWhereTheCaretIsNot() {
    let textView = HostFileTextView(usingTextLayoutManager: false)
    textView.onCompose = { true }
    textView.setMarkedText(
      "´", selectedRange: NSRange(location: 1, length: 0),
      replacementRange: NSRange(location: NSNotFound, length: 0))
    #expect(!textView.hasMarkedText())
    #expect(textView.string.isEmpty)
  }

  /// Two texts, and how much they have in common at their ends: as they are stored, and in whole
  /// characters.
  private let differences: [(old: String, new: String, ends: [Int], whole: [Int])] = [
    ("one two", "xone two", [0, 7], [0, 7]),
    ("one two", "one twox", [7, 0], [7, 0]),
    ("one two", "one two", [7, 0], [7, 0]),
    ("", "one", [0, 0], [0, 0]),
    ("one", "", [0, 0], [0, 0]),
    // The two emoji have their first half in common.
    ("a😀b", "a😁b", [2, 1], [1, 1]),
    // And these the second.
    ("a😀b", "a\u{1FA00}b", [1, 2], [1, 1]),
    ("cafe au", "cafe\u{301} au", [4, 3], [3, 3]),
    ("cafe", "cafe\u{301}", [4, 0], [3, 0]),
    ("cafe\u{301}", "cafe", [4, 0], [3, 0]),
    // Flags and families are characters of several signs.
    ("a🇧🇷b", "a🇧🇪b", [4, 1], [1, 1]),
    ("a👨‍👩‍👧b", "a👨‍👩‍👦b", [8, 1], [1, 1]),
    ("a\r\nb", "a\nb", [1, 2], [1, 2]),
    ("aaa", "aaaa", [3, 0], [3, 0]),
  ]

  @Test func whatTwoTextsHaveInCommonAtTheirEnds() {
    for (old, new, ends, whole) in differences {
      let same = TextDifference.ends(old, new)
      #expect([same.head, same.tail] == ends, "\(old) \(new)")
      let characters = TextDifference.wholeCharacters(same, old, new)
      #expect([characters.head, characters.tail] == whole, "\(old) \(new)")
    }
  }
#endif
