#if os(macOS)
  import AppKit
  import SoyehtProtocol

  /// Holds the text view of a writing pane at the place its page has in the document, between the
  /// space of the lines that are not loaded. When another page takes the place of the text, or its
  /// lines wrap anew, the line at the top of the visible part stays where it is on screen.
  @MainActor public final class WritingPageView: NSView {
    private let textView: NSTextView
    private weak var clip: NSClipView?
    private let followsWidth: Bool
    private var geometry = WritingPageGeometry()
    /// The text and its place are being changed: a scroll that comes of it is not the person's.
    private var isPlacing = false
    private var lineStarts: [Int]?
    /// The text last drawn, as it was given: AppKit changes the fonts of the one it holds.
    private let drawn = NSMutableAttributedString()
    private var markdown = WritingMarkdownPage()
    /// Where the text goes once the pane has a size.
    private var unplaced: Place?
    /// The least height of the page of a pane that draws one.
    public var minimumHeight: CGFloat = 0

    /// Becomes the document of `scroll`. With `followsWidth` the text has the width of the pane.
    public init(holding textView: NSTextView, in scroll: NSScrollView, followsWidth: Bool) {
      self.textView = textView
      self.followsWidth = followsWidth
      clip = scroll.contentView
      super.init(frame: textView.frame)
      autoresizesSubviews = false
      addSubview(textView)
      scroll.documentView = self
      for view in [textView, scroll.contentView] {
        view.postsFrameChangedNotifications = true
        NotificationCenter.default.addObserver(
          self, selector: #selector(sizeChanged(_:)), name: NSView.frameDidChangeNotification,
          object: view)
      }
    }

    @available(*, unavailable) required init?(coder: NSCoder) { nil }

    public override var isFlipped: Bool { true }

    /// A click beside the text is one in the text view, as when that was the whole document.
    public override func mouseDown(with event: NSEvent) {
      let point = convert(event.locationInWindow, from: nil)
      if point.y >= textView.frame.minY, point.y < textView.frame.maxY {
        textView.mouseDown(with: event)
      }
    }

    // MARK: What is on screen

    /// Whether the text is laid out at its place, so that the lines on screen are known.
    private var isPlaced: Bool { !isPlacing && unplaced == nil && hasSize }

    private var hasSize: Bool { clip.map { $0.bounds.width > 0 && $0.bounds.height > 0 } ?? false }

    /// The part of the text view that is on screen, in its own coordinates. It goes past the text
    /// where lines are not loaded.
    public var visibleText: NSRect { clip.map { textView.convert($0.bounds, from: $0) } ?? .zero }

    /// The first line on screen, and how many there are.
    var visibleLines: (from: UInt32, count: UInt32) {
      guard let bounds = clip?.bounds else { return (0, 1) }
      let from = line(at: bounds.minY)
      return (from, max(from, line(at: bounds.maxY)) - from + 1)
    }

    /// The lines on screen for the pager, or nil while they are not those of the page of `view`:
    /// the text is being given its place, or that page is not drawn.
    public func shown(of view: EditorFileView, as text: WritingViewportText) -> EditorPager.Shown? {
      guard isPlaced, text.holds(view) else { return nil }
      let lines = visibleLines
      return EditorPager.Shown(visibleFrom: lines.from, visibleLines: lines.count, of: view)
    }

    // MARK: Changing the text

    /// Runs `change`, which gives the text view its new text, and gives that its place: that of
    /// `page`, or the one the text had. The caret of a jump, `landing`, is brought on screen.
    /// `restyles` says that every line may have another height.
    public func replaceText(
      with page: FileReadResult? = nil, landing: NSRange? = nil, restyles: Bool = false,
      _ change: () -> Void
    ) {
      guard !isPlacing else { return change() }
      let top = page != nil || restyles ? visibleTop(before: page) : nil
      isPlacing = true
      defer { isPlacing = false }
      change()
      lineStarts = nil
      let measures = page.map { geometry.place($0) } ?? false
      guard hasSize else {
        unplaced =
          landing.map { Place(line: line(ofCharacter: $0.location), offset: 0) } ?? top ?? unplaced
        return
      }
      fit(measures: measures || restyles)
      if let landing {
        textView.scrollRangeToVisible(landing)
      } else if let top {
        scroll(to: top)
      }
    }

    /// Gives the text view the Markdown `source`, with the looks that `style` gives its lines. Call
    /// it in the closure of `replaceText` only, which then gives the view its height and its place.
    /// Only what is not there yet is styled and laid out, so a key costs its own line and not the
    /// whole page. `anew` says that `style` gives other looks than it did.
    public func show(
      _ source: String, firstLine: UInt32, activeLine: UInt32, anew: Bool = false,
      style: (WritingMarkdownProjection) -> NSAttributedString
    ) {
      guard let storage = textView.textStorage else { return }
      if anew || !(storage.string as NSString).isEqual(to: drawn.string) {
        for text in [storage, drawn] as [NSMutableAttributedString] {
          text.setAttributedString(NSAttributedString())
        }
        markdown = WritingMarkdownPage()
      }
      let change = markdown.update(source: source, firstLine: firstLine, activeLine: activeLine)
      put(style(change.projection), inPlaceOf: change.range)
    }

    /// Puts `text` in the place of `range`. What both have at their ends stays as it is.
    func put(_ text: NSAttributedString, inPlaceOf range: NSRange) {
      let old = drawn.attributedSubstring(from: range)
      let same = TextDifference.wholeCharacters(
        old.ends(sharedWith: text), old.string, text.string)
      let put = NSRange(location: same.head, length: text.length - same.tail - same.head)
      let taken = NSRange(
        location: range.location + same.head, length: range.length - same.tail - same.head)
      guard put.length > 0 || taken.length > 0 else { return }
      drawn.replaceCharacters(in: range, with: text)
      textView.textStorage?.replaceCharacters(in: taken, with: text.attributedSubstring(from: put))
    }

    @objc private func sizeChanged(_ notification: Notification) {
      guard !isPlacing, hasSize, let clip else { return }
      let rewraps = unplaced != nil || followsWidth && textView.frame.width != clip.bounds.width
      let top = rewraps ? unplaced ?? visibleTop(before: nil) : nil
      unplaced = nil
      isPlacing = true
      defer { isPlacing = false }
      fit(measures: rewraps)
      if let top { scroll(to: top) }
    }

    /// Lays out all of the page, whose height is needed, and gives every view its place.
    private func fit(measures: Bool) {
      guard let clip, let layout = textView.layoutManager, let container = textView.textContainer
      else { return }
      if followsWidth, textView.frame.width != clip.bounds.width {
        textView.setFrameSize(NSSize(width: clip.bounds.width, height: textView.frame.height))
      }
      layout.ensureLayout(for: container)
      if measures { geometry.measure(height: layout.usedRect(for: container).height) }
      let rest = clip.bounds.height - geometry.above - geometry.below
      textView.minSize.height = max(minimumHeight, rest)
      textView.sizeToFit()
      geometry.pageHeight = textView.frame.height
      textView.setFrameOrigin(NSPoint(x: 0, y: geometry.above))
      setFrameSize(NSSize(width: textView.frame.width, height: geometry.height))
    }

    // MARK: The line at the top

    /// A place on screen: how far below the top of `line` it is.
    private struct Place {
      let line: UInt32
      let offset: CGFloat
      /// The line was not loaded, so the offset is one in a line of average height.
      var isGuess = false
    }

    /// What is at the top of the visible part, or the start of `page` when it is the first of its
    /// document here.
    private func visibleTop(before page: FileReadResult?) -> Place? {
      if let page, page.file.fileId != geometry.fileId {
        return Place(line: page.fromLine, offset: page.fromLine == 0 ? -textInset : 0)
      }
      guard let y = clip?.bounds.minY else { return nil }
      let line = line(at: y)
      return Place(line: line, offset: y - top(of: line), isGuess: !isLoaded(line))
    }

    private var textInset: CGFloat { textView.textContainerOrigin.y }

    private func scroll(to place: Place) {
      guard let clip else { return }
      // A line that was loaded meanwhile is shown from its start.
      let y = top(of: place.line) + (place.isGuess && isLoaded(place.line) ? 0 : place.offset)
      guard abs(clip.bounds.minY - y) > 0.25 else { return }
      let last = max(0, frame.height - clip.bounds.height)
      clip.scroll(to: NSPoint(x: clip.bounds.minX, y: min(max(0, y), last)))
      clip.enclosingScrollView?.reflectScrolledClipView(clip)
    }

    private func line(at y: CGFloat) -> UInt32 {
      let inPage = y - textView.frame.minY
      guard inPage >= 0, inPage < textView.frame.height, let layout = textView.layoutManager,
        let container = textView.textContainer, layout.numberOfGlyphs > 0
      else { return geometry.line(at: y) }
      let glyph = layout.glyphIndex(for: NSPoint(x: 0, y: inPage - textInset), in: container)
      return line(ofCharacter: layout.characterIndexForGlyph(at: glyph))
    }

    private func line(ofCharacter character: Int) -> UInt32 {
      let starts = starts()
      var (low, high) = (0, starts.count)
      while high - low > 1 {
        let middle = (low + high) / 2
        if starts[middle] <= character { low = middle } else { high = middle }
      }
      return geometry.firstLine + UInt32(low)
    }

    private func isLoaded(_ line: UInt32) -> Bool {
      line >= geometry.firstLine && Int(line - geometry.firstLine) < starts().count
    }

    private func top(of line: UInt32) -> CGFloat {
      guard isLoaded(line), let layout = textView.layoutManager
      else { return geometry.top(of: line) }
      let start = starts()[Int(line - geometry.firstLine)]
      let rect =
        start < (textView.string as NSString).length
        ? layout.lineFragmentRect(
          forGlyphAt: layout.glyphIndexForCharacter(at: start), effectiveRange: nil)
        : layout.extraLineFragmentRect
      return textView.frame.minY + textInset + rect.minY
    }

    /// Where each line of the text begins.
    private func starts() -> [Int] {
      if let lineStarts { return lineStarts }
      let text = textView.string as NSString
      var starts = [0]
      while let last = starts.last {
        let rest = NSRange(location: last, length: text.length - last)
        let end = text.range(of: "\n", range: rest)
        if end.location == NSNotFound { break }
        starts.append(NSMaxRange(end))
      }
      lineStarts = starts
      return starts
    }
  }

  extension NSAttributedString {
    /// How much this text and `other` have in common at their ends, letters and attributes.
    fileprivate func ends(sharedWith other: NSAttributedString) -> (head: Int, tail: Int) {
      let letters = TextDifference.ends(string, other.string)
      var head = 0
      while head < letters.head, let run = run(at: head, sharedWith: other, at: head) {
        head = min(letters.head, run.end)
      }
      var tail = 0
      while tail < letters.tail,
        let run = run(at: length - tail - 1, sharedWith: other, at: other.length - tail - 1)
      {
        tail = min(letters.tail, tail + run.before)
      }
      return (head, tail)
    }

    /// The letters around the one at `place` that have its attributes here, and in `other` around
    /// `there`: where they end, and how many go up to and with it. Nil when the two differ.
    private func run(
      at place: Int, sharedWith other: NSAttributedString, at there: Int
    ) -> (end: Int, before: Int)? {
      var (mine, theirs) = (NSRange(), NSRange())
      let attributes = attributes(at: place, effectiveRange: &mine) as NSDictionary
      guard attributes.isEqual(to: other.attributes(at: there, effectiveRange: &theirs)) else {
        return nil
      }
      return (
        place + min(NSMaxRange(mine) - place, NSMaxRange(theirs) - there),
        min(place - mine.location, there - theirs.location) + 1
      )
    }
  }
#endif
