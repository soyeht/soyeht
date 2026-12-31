import AppKit
import SoyehtClient
import SoyehtProtocol
import SwiftUI

struct WritingTextViewport: WritingScrollViewport {
  @Bindable var client: EngineClient
  let view: EditorFileView
  let document: WritingDocument
  @Binding var selection: SoyehtProtocol.TextRange?
  @Binding var selectedText: String?
  @Binding var selectionGeometry: PaneLayoutRect?
  @Binding var activeLine: UInt32
  /// The jump the client holds: a new one draws the pane again.
  let navigationTarget: EditorNavigationTarget?
  let onEditingActivity: () -> Void
  let onFormatShortcut: (WritingFormatKind, SoyehtProtocol.TextRange, String?) -> Void

  @MainActor
  final class Coordinator: WritingTextDelegate, WritingViewportCoordinator {
    var parent: WritingTextViewport
    var client: EngineClient { parent.client }
    var file: EditorFileView { parent.view }
    /// TextKit 1: the page is laid out in full, and its height known, when it is drawn.
    let textView = WritingImagePasteTextView(usingTextLayoutManager: false)
    let caret = EditorCaretKeeper()
    private let pager = EditorPager()
    private var pageView: WritingPageView?
    var text = WritingViewportText()
    private var drawnLook: Look?
    private var rendering = false
    private weak var scrollView: NSScrollView?

    /// What every line on the page has its looks from.
    private struct Look: Equatable {
      let font: WritingFont
      let theme: TerminalColorTheme
      let focus: Bool
    }

    private var look: Look {
      Look(
        font: parent.document.font, theme: SoyehtThemeStore.shared.activeTheme,
        focus: parent.document.focusMode)
    }

    init(_ parent: WritingTextViewport) { self.parent = parent }

    func makeScrollView() -> NSScrollView {
      let scroll = NSScrollView.writingScrollView()
      let pageView = WritingPageView(holding: textView, in: scroll, followsWidth: true)
      self.pageView = pageView
      scroll.contentView.postsBoundsChangedNotifications = true
      NotificationCenter.default.addObserver(
        self, selector: #selector(viewportDidScroll(_:)),
        name: NSView.boundsDidChangeNotification, object: scroll.contentView)
      scrollView = scroll
      configureTextView()
      listen()
      turnPages(with: pager, on: pageView)
      textView.writingFormatShortcutHandler = { [weak self] kind in
        self?.applyFormatShortcut(kind)
      }
      return scroll
    }

    func update(_ scrollView: NSScrollView) { redraw() }

    func redraw() {
      guard let (page, taken, landing) = takePage() else { return }
      pager.follow(page.file.fileId, in: parent.client)
      if taken != nil || drawnLook?.font != look.font || drawnLook?.theme != look.theme {
        render(
          selection: taken ?? textView.selectedRange(), page: taken == nil ? nil : page,
          landing: landing, restyles: true)
      } else if parent.activeLine != caretLine || drawnLook != look {
        render(selection: text.clamped(textView.selectedRange()))
      }
      if let landing { textView.showLanding(landing) }
      publishSelectionGeometry(deferred: true)
      if text.holds(parent.view) { pager.drew(page) }
      pager.needsPage()
    }

    func textViewDidChangeSelection(_ notification: Notification) {
      guard !rendering else { return }
      let range = textView.selectedRange()
      guard placeCaret() != nil, let selected = text.wireRange(range) else { return }
      parent.selection = selected
      parent.selectedText = range.length > 0 ? text.text(in: range) : nil
      publishSelectionGeometry()
      if parent.activeLine != selected.start.line {
        parent.activeLine = selected.start.line
        render(selection: range)
      }
    }

    override func edit(_ range: NSRange, _ replacement: String) {
      guard let change = type(replacement, over: range) else { return }
      parent.onEditingActivity()
      let cursorPosition = text.position(utf16Offset: change.cursor) ?? change.edit.range.start
      parent.activeLine = cursorPosition.line
      parent.selection = SoyehtProtocol.TextRange(start: cursorPosition, end: cursorPosition)
      parent.selectedText = nil
      parent.selectionGeometry = nil
      render(selection: NSRange(location: change.cursor, length: 0))
      textView.scrollRangeToVisible(textView.selectedRange())
    }

    func textView(_ textView: NSTextView, doCommandBy selector: Selector) -> Bool {
      parent.client.does(selector, of: textView, caret: caret, in: parent.view)
    }

    private func render(
      selection: NSRange, page: FileReadResult? = nil, landing: NSRange? = nil,
      restyles: Bool = false
    ) {
      rendering = true
      let look = self.look
      let clamped = text.clamped(selection)
      let activeLine = caret.away?.line ?? text.line(utf16Offset: clamped.location)
      pageView?.replaceText(with: page, landing: landing, restyles: restyles && page == nil) {
        pageView?.show(
          text.source, firstLine: text.firstLine, activeLine: activeLine,
          anew: look != drawnLook
        ) { WritingTextStyle.attributed($0, font: look.font, focus: look.focus) }
        textView.setSelectedRange(clamped)
      }
      drawnLook = look
      textView.needsDisplay = true
      rendering = false
      syncSelection(activeLine: activeLine, range: clamped)
      publishSelectionGeometry(deferred: true)
    }

    private func syncSelection(activeLine: UInt32, range: NSRange) {
      let selected = caret.away == nil ? text.wireRange(range) : nil
      let chosen = caret.away == nil && range.length > 0 ? text.text(in: range) : nil
      guard
        parent.activeLine != activeLine || !sameRange(parent.selection, selected)
          || parent.selectedText != chosen
      else { return }
      Task { @MainActor [weak self] in
        guard let self else { return }
        let current = text.clamped(textView.selectedRange())
        let line = caretLine
        let wire = caret.away == nil ? text.wireRange(current) : nil
        let currentText = caret.away == nil && current.length > 0 ? text.text(in: current) : nil
        if parent.activeLine != line { parent.activeLine = line }
        if !sameRange(parent.selection, wire) { parent.selection = wire }
        if parent.selectedText != currentText { parent.selectedText = currentText }
      }
    }

    private func sameRange(
      _ lhs: SoyehtProtocol.TextRange?, _ rhs: SoyehtProtocol.TextRange?
    ) -> Bool {
      switch (lhs, rhs) {
      case (nil, nil): true
      case (let a?, let b?):
        a.start.line == b.start.line && a.start.column == b.start.column
          && a.end.line == b.end.line && a.end.column == b.end.column
      default: false
      }
    }

    @objc private func viewportDidScroll(_ notification: Notification) {
      publishSelectionGeometry()
      pager.needsPage()
    }

    private func publishSelectionGeometry(deferred: Bool = false) {
      if deferred {
        Task { @MainActor [weak self] in self?.publishSelectionGeometry() }
        return
      }
      guard scrollView != nil else {
        parent.selectionGeometry = nil
        return
      }
      let selectedRange = textView.selectedRange()
      guard selectedRange.length > 0, let layoutManager = textView.layoutManager,
        let textContainer = textView.textContainer
      else {
        parent.selectionGeometry = nil
        return
      }
      let glyphRange = layoutManager.glyphRange(
        forCharacterRange: selectedRange, actualCharacterRange: nil)
      var rect = layoutManager.boundingRect(forGlyphRange: glyphRange, in: textContainer)
      rect.origin.x += textView.textContainerOrigin.x
      rect.origin.y += textView.textContainerOrigin.y
      let visible = textView.visibleRect
      let clipped = rect.intersection(visible)
      guard !clipped.isNull, clipped.width > 0, clipped.height > 0 else {
        parent.selectionGeometry = nil
        return
      }
      parent.selectionGeometry = PaneLayoutRect(
        origin: PaneLayoutPoint(
          x: clipped.minX - visible.minX,
          y: clipped.minY - visible.minY),
        size: PaneLayoutSize(width: clipped.width, height: clipped.height))
    }

    private func applyFormatShortcut(_ kind: WritingFormatKind) {
      let selectedRange = textView.selectedRange()
      guard selectedRange.length > 0,
        let range = text.wireRange(selectedRange)
      else { return }
      parent.onFormatShortcut(kind, range, text.text(in: selectedRange))
    }

    private func configureTextView() {
      textView.configureWritingEditing(delegate: self)
      // The pure writing plan owns both the 66-character cap and the page inset.
      textView.configureWritingColumn(inset: .zero)
      acceptImages()
    }
  }
}

@MainActor private enum WritingTextStyle {
  static func attributed(
    _ projection: WritingMarkdownProjection, font: WritingFont, focus: Bool
  ) -> NSAttributedString {
    let base = MacTheme.proseNSFont(font, PaneLayoutContentMetrics.textFontPointSize)
    let paragraph = paragraphStyle(lineHeight: PaneLayoutContentMetrics.textLineHeight)
    let result = NSMutableAttributedString(
      string: projection.text,
      attributes: [
        .font: base, .foregroundColor: NSColor(MacTheme.ink), .paragraphStyle: paragraph,
      ])
    for line in projection.lines { style(line, in: result, font: font, focus: focus) }
    for span in projection.spans { style(span, in: result, base: base) }
    return result
  }

  private static func style(
    _ line: WritingMarkdownLine, in result: NSMutableAttributedString,
    font: WritingFont, focus: Bool
  ) {
    guard line.range.length > 0 else { return }
    let color = focus && !line.rawSyntax ? NSColor(MacTheme.muted) : NSColor(MacTheme.ink)
    result.addAttribute(.foregroundColor, value: color, range: line.range)
    switch line.kind {
    case .heading(let level):
      let size: CGFloat = level == 1 ? 34 : (level == 2 ? 28 : 23)
      result.addAttributes(
        [
          .font: MacTheme.proseNSFont(font, size, bold: true),
          .paragraphStyle: paragraphStyle(lineHeight: size + 15),
        ],
        range: line.range)
    case .listItem(let depth, _):
      result.addAttribute(
        .paragraphStyle, value: indented(22 + CGFloat(depth * 20)), range: line.range)
    case .quote:
      result.addAttributes(
        [.foregroundColor: NSColor(MacTheme.secondary), .paragraphStyle: indented(28)],
        range: line.range)
    case .codeFence:
      result.addAttributes(
        [
          .font: MacTheme.monoNSFont(11), .foregroundColor: NSColor(MacTheme.muted),
          .paragraphStyle: paragraphStyle(lineHeight: 12),
        ],
        range: line.range)
    case .code:
      result.addAttributes(
        [
          .font: MacTheme.monoNSFont(13), .backgroundColor: NSColor(MacTheme.well),
          .paragraphStyle: indented(18),
        ],
        range: line.range)
    case .table:
      result.addAttributes(
        [
          .font: MacTheme.monoNSFont(13), .foregroundColor: color,
          .paragraphStyle: tableStyle(), .backgroundColor: NSColor(MacTheme.well),
        ], range: line.range)
    case .image:
      result.addAttributes([.foregroundColor: NSColor(MacTheme.accent)], range: line.range)
    case .blank, .paragraph:
      break
    }
  }

  private static func style(
    _ span: WritingMarkdownSpan, in result: NSMutableAttributedString, base: NSFont
  ) {
    let range = NSRange(location: span.location, length: span.length)
    guard NSMaxRange(range) <= result.length else { return }
    switch span.kind {
    case .strong:
      result.addAttribute(
        .font, value: NSFontManager.shared.convert(base, toHaveTrait: .boldFontMask), range: range)
    case .emphasis:
      result.addAttribute(
        .font, value: NSFontManager.shared.convert(base, toHaveTrait: .italicFontMask), range: range
      )
    case .inlineCode:
      result.addAttributes(
        [.font: MacTheme.monoNSFont(14), .backgroundColor: NSColor(MacTheme.well)], range: range)
    case .link:
      result.addAttributes(
        [
          .foregroundColor: NSColor(MacTheme.accent),
          .underlineStyle: NSUnderlineStyle.single.rawValue,
        ], range: range)
    case .syntax:
      result.addAttributes(
        [.font: MacTheme.monoNSFont(13), .foregroundColor: NSColor(MacTheme.muted)], range: range)
    }
  }

  private static func paragraphStyle(lineHeight: CGFloat) -> NSParagraphStyle {
    let style = NSMutableParagraphStyle()
    style.minimumLineHeight = lineHeight
    style.maximumLineHeight = lineHeight
    style.paragraphSpacing = 10
    return style
  }

  private static func indented(_ value: CGFloat) -> NSParagraphStyle {
    let style =
      paragraphStyle(lineHeight: 31) as? NSMutableParagraphStyle ?? NSMutableParagraphStyle()
    style.firstLineHeadIndent = value
    style.headIndent = value
    return style
  }

  private static func tableStyle() -> NSParagraphStyle {
    let style = NSMutableParagraphStyle()
    style.minimumLineHeight = 27
    style.maximumLineHeight = 27
    style.paragraphSpacing = 0
    style.headIndent = 12
    style.firstLineHeadIndent = 12
    style.tailIndent = -12
    style.defaultTabInterval = 180
    style.tabStops = stride(from: 180, through: 1_080, by: 180).map {
      NSTextTab(textAlignment: .left, location: CGFloat($0), options: [:])
    }
    return style
  }
}
