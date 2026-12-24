#if os(macOS)
  import AppKit

  /// Geometry of the paged code text view on the Mac.
  ///
  /// Without soft wrap, lines never wrap, so the view grows sideways with its longest line; it
  /// must also never be narrower than the visible area. AppKit shrinks a horizontally resizable
  /// text view to its text, and a click to the right of a page of short lines then landed on
  /// the clip view instead of the text, so nothing happened.
  ///
  /// With soft wrap the view is exactly as wide as the visible area and its text container
  /// holds `columns` cells, so AppKit breaks lines where `EditorWrapLayout` does.
  @MainActor public enum EditorTextLayout {
    public static func configure(
      _ textView: NSTextView, wrapColumns: Int? = nil, characterWidth: CGFloat = 0
    ) {
      textView.minSize = .zero
      textView.maxSize = NSSize(
        width: CGFloat.greatestFiniteMagnitude, height: CGFloat.greatestFiniteMagnitude)
      textView.isVerticallyResizable = true
      textView.isHorizontallyResizable = wrapColumns == nil
      textView.autoresizingMask = [.width]
      textView.textContainer?.widthTracksTextView = false
      let padding = textView.textContainer?.lineFragmentPadding ?? 0
      // A quarter point of slack keeps the last cell from wrapping on rounding, and is far
      // narrower than one more cell.
      let width =
        wrapColumns.map { CGFloat($0) * characterWidth + 2 * padding + 0.25 }
        ?? CGFloat.greatestFiniteMagnitude
      textView.textContainer?.containerSize = NSSize(
        width: width, height: CGFloat.greatestFiniteMagnitude)
    }

    /// Puts `head` before the text and keeps every selection on the text it was on. The text
    /// after it keeps its attributes; nothing reaches the delegate, as with a page render.
    public static func prepend(_ head: NSAttributedString, to textView: NSTextView) {
      guard let storage = textView.textStorage, head.length > 0 else { return }
      let selections = textView.selectedRanges.map(\.rangeValue)
      storage.beginEditing()
      storage.insert(head, at: 0)
      storage.endEditing()
      textView.selectedRanges = selections.map {
        NSValue(range: NSRange(location: $0.location + head.length, length: $0.length))
      }
    }

    /// Puts a local edit on screen and follows the caret. The editor writes its edits into the
    /// storage itself, so AppKit does not scroll to them as it does for its own typing.
    public static func apply(_ plan: EditorInputPlan, to textView: NSTextView) {
      let changes = plan.replacements.filter { $0.range.length > 0 || !$0.text.isEmpty }
      if !changes.isEmpty {
        let storage = textView.textStorage
        storage?.beginEditing()
        for replacement in changes.sorted(by: { $0.range.location > $1.range.location }) {
          storage?.replaceCharacters(in: replacement.range, with: replacement.text)
        }
        storage?.endEditing()
        textView.didChangeText()
      }
      makeRoom(in: textView, upTo: plan.selections)
      select(plan.selections, in: textView)
    }

    /// Selects `ranges` and brings into view, down and sideways, the end of the first one that
    /// moved: the caret, or the end a Vim visual motion drags.
    public static func select(_ ranges: [NSRange], in textView: NSTextView) {
      let before = textView.selectedRange()
      textView.selectedRanges = ranges.map(NSValue.init(range:))
      let range = textView.selectedRange()
      let startMoved =
        range.location < before.location
        || (range.location > before.location && NSMaxRange(range) == NSMaxRange(before))
      let end = startMoved ? range.location : NSMaxRange(range)
      textView.scrollRangeToVisible(NSRange(location: end, length: 0))
    }

    /// The paragraph style of code: fixed line height, tab stops every
    /// `EditorWrapLayout.tabWidth` cells and, with soft wrap, breaks between any two characters.
    public static func paragraphStyle(
      lineHeight: CGFloat, characterWidth: CGFloat, wraps: Bool
    ) -> NSParagraphStyle {
      let paragraph = NSMutableParagraphStyle()
      paragraph.minimumLineHeight = lineHeight
      paragraph.maximumLineHeight = lineHeight
      paragraph.tabStops = []
      paragraph.defaultTabInterval = CGFloat(EditorWrapLayout.tabWidth) * characterWidth
      paragraph.lineBreakMode = wraps ? .byCharWrapping : .byClipping
      return paragraph
    }

    /// Cells per row for a text view whose visible area is `visibleWidth` points wide.
    public static func wrapColumns(
      _ textView: NSTextView, visibleWidth: CGFloat, characterWidth: CGFloat
    ) -> Int {
      let padding = textView.textContainer?.lineFragmentPadding ?? 0
      return EditorWrapLayout.columns(
        fitting: Double(visibleWidth - 2 * textView.textContainerInset.width - 2 * padding),
        characterWidth: Double(characterWidth))
    }

    /// Sizes the text view for the whole virtual document: at least the
    /// visible width, so a click past a short line's end still reaches the
    /// text view, which puts the caret at that line's end. With soft wrap it
    /// is exactly the visible width, so nothing scrolls sideways.
    ///
    /// `documentHeight` is the least height. The view is taller only while the text held ends
    /// below it: lines typed that the engine has not counted yet, or separators at which only
    /// AppKit starts a row.
    public static func fit(_ textView: NSTextView, visible: NSSize, documentHeight: CGFloat) {
      let least = max(visible.height, documentHeight)
      textView.minSize = NSSize(width: visible.width, height: least)
      let height = max(least, heldTextEnd(textView))
      let wraps = !textView.isHorizontallyResizable
      let width = wraps ? visible.width : max(visible.width, textView.frame.width)
      if abs(textView.frame.height - height) > 0.5 || textView.frame.width < visible.width
        || (wraps && abs(textView.frame.width - width) > 0.5)
      {
        textView.setFrameSize(NSSize(width: width, height: height))
      }
    }

    /// Makes the view tall enough for a line just typed, before the view scrolls to it: AppKit may
    /// size the view only later, and a scroll ends at the height the view has.
    private static func makeRoom(in textView: NSTextView, upTo selections: [NSRange]) {
      let end = selections.map(NSMaxRange).max() ?? 0
      textView.layoutManager?.ensureLayout(
        forCharacterRange: NSRange(location: 0, length: end))
      let height = heldTextEnd(textView)
      if height > textView.frame.height + 0.5 {
        textView.setFrameSize(NSSize(width: textView.frame.width, height: height))
      }
    }

    /// The part of the top inset that stands for the lines of the file above the text held; the
    /// rest is the margin, as wide as at the sides.
    static func linesAbove(_ textView: NSTextView) -> CGFloat {
      max(0, textView.textContainerInset.height - textView.textContainerInset.width)
    }

    /// Where the text laid out so far ends in the view, with the margin below it.
    private static func heldTextEnd(_ textView: NSTextView) -> CGFloat {
      guard textView.textLayoutManager == nil, let layout = textView.layoutManager,
        let container = textView.textContainer
      else { return 0 }
      let inset = textView.textContainerInset
      return linesAbove(textView) + layout.usedRect(for: container).maxY + 2 * inset.width
    }
  }
#endif
