import AppKit
import SoyehtClient
import SoyehtProtocol
import SwiftUI

struct ScreenplayViewport: WritingScrollViewport {
  @Bindable var client: EngineClient
  let view: EditorFileView
  let document: WritingDocument
  let structure: WritingStructureResult
  let pageSize: PaneLayoutSize
  let scale: Double
  @Binding var activeLine: UInt32
  /// The jump the client holds: a new one draws the pane again.
  let navigationTarget: EditorNavigationTarget?
  @Binding var editRequest: ScreenplayEditRequest?
  @Binding var hoveredLine: UInt32?
  @Binding var hoverY: CGFloat
  @Binding var elementMenuAnchor: PaneLayoutPoint?
  @Binding var showingElementMenu: Bool
  @Binding var smartTypeKind: ScreenplayElementKind
  @Binding var smartTypeSuggestions: [String]
  let onEditingActivity: () -> Void

  @MainActor
  final class Coordinator: WritingTextDelegate, WritingViewportCoordinator {
    var parent: ScreenplayViewport
    var client: EngineClient { parent.client }
    var file: EditorFileView { parent.view }
    let textView = ScreenplayTextView(usingTextLayoutManager: false)
    let caret = EditorCaretKeeper()
    private let pager = EditorPager()
    private var pageView: WritingPageView?
    private struct RangeKey: Equatable {
      let source: String
      let firstLine: UInt32
      let structureKey: String
      let assumedKinds: ScreenplayAssumedKinds
    }

    private struct StyleKey: Equatable {
      let source: String
      let firstLine: UInt32
      let structureKey: String
      let assumedKinds: ScreenplayAssumedKinds
      let activeLine: UInt32?
      let focusMode: Bool
      let theme: TerminalColorTheme
    }

    var text = WritingViewportText()
    private var assumedKinds = ScreenplayAssumedKinds()
    private var cachedRangeKey: RangeKey?
    private var cachedElementRanges: [(kind: ScreenplayElementKind, range: NSRange)] = []
    private var cachedVariantRanges: [NSRange] = []
    private var renderedTheme: TerminalColorTheme?
    private var renderedStyleKey: StyleKey?
    private var applying = false
    private var appliedRequest: UUID?
    private weak var scrollView: NSScrollView?

    init(_ parent: ScreenplayViewport) { self.parent = parent }

    func makeScrollView() -> NSScrollView {
      let scroll = NSScrollView.writingScrollView()
      configure(scroll)
      let pageView = WritingPageView(holding: textView, in: scroll, followsWidth: false)
      self.pageView = pageView
      listen()
      turnPages(with: pager, on: pageView)
      NotificationCenter.default.addObserver(
        self, selector: #selector(viewportDidScroll(_:)),
        name: NSView.boundsDidChangeNotification, object: scroll.contentView)
      scrollView = scroll
      applyPageGeometry(scroll)
      return scroll
    }

    func redraw() { if let scrollView { update(scrollView) } }

    func update(_ scrollView: NSScrollView) {
      let previousSource = text.source
      let previousFirstLine = text.firstLine
      guard let (viewport, taken, landing) = takePage() else { return }
      pager.follow(viewport.file.fileId, in: parent.client)
      applyPageGeometry(scrollView)
      if text.source != previousSource || text.firstLine != previousFirstLine {
        assumedKinds.apply(.pageChanged)
      } else {
        let hasPending =
          parent.client.hasPendingWritingEdits(viewport.file.fileId)
          || viewport.file.revision != parent.view.file.revision
        assumedKinds.apply(
          .structure(
            revision: parent.structure.document.file.revision,
            pageRevision: viewport.file.revision,
            hasPendingEdits: hasPending))
      }
      let theme = SoyehtThemeStore.shared.activeTheme
      let selection = text.clamped(taken ?? textView.selectedRange())
      let activeLine = caret.away?.line ?? text.line(utf16Offset: selection.location)
      if taken != nil || renderedTheme != theme {
        renderedTheme = theme
        render(
          selection: selection, page: taken == nil ? nil : viewport, landing: landing)
      } else {
        if renderedStyleKey != styleKey(activeLine: activeLine, theme: theme) {
          restyle(selection: selection, activeLine: activeLine)
        }
        showCaretLine(in: parent.$activeLine)
      }
      if let landing { textView.showLanding(landing) }
      if let request = parent.editRequest, request.id != appliedRequest {
        appliedRequest = request.id
        // Taken from the pane so a remounted viewport cannot replay it, once this update of
        // the view is over: a write made inside it can be lost.
        let held = parent.$editRequest
        Task { if held.wrappedValue?.id == request.id { held.wrappedValue = nil } }
        if ScreenplayInteraction.editRequestMatchesViewport(
          requestFileId: request.fileId, requestRevision: request.revision,
          viewportFileId: parent.view.file.fileId,
          viewportRevision: parent.view.file.revision)
        {
          apply(request)
        }
      }
      textView.hoverHandler = { [weak self] point in self?.hover(at: point) }
      textView.hoverEnded = { [weak self] in self?.parent.hoveredLine = nil }
      publishElementMenuAnchor(deferred: true)
      if text.holds(parent.view) { pager.drew(viewport) }
      pager.needsPage()
    }

    private func applyPageGeometry(_ scrollView: NSScrollView) {
      let page = NSSize(width: parent.pageSize.width, height: parent.pageSize.height)
      let currentHeight = max(page.height, textView.frame.height)
      if abs(textView.frame.width - page.width) > 0.25
        || abs(textView.frame.height - currentHeight) > 0.25
      {
        textView.setFrameSize(NSSize(width: page.width, height: currentHeight))
      }
      pageView?.minimumHeight = page.height
      textView.maxSize = NSSize(width: page.width, height: .greatestFiniteMagnitude)
      if let container = textView.textContainer {
        let textWidth = max(0, page.width - 2 * textView.textContainerInset.width)
        let containerSize = NSSize(width: textWidth, height: .greatestFiniteMagnitude)
        if abs(container.containerSize.width - containerSize.width) > 0.25
          || container.containerSize.height != containerSize.height
        {
          container.containerSize = containerSize
        }
      }

      let scale = CGFloat(parent.scale)
      scrollView.allowsMagnification = true
      scrollView.minMagnification = 0.1
      scrollView.maxMagnification = 1
      if abs(scrollView.magnification - scale) > 0.000_1 {
        scrollView.magnification = scale
      }
      scrollView.minMagnification = scale
      scrollView.maxMagnification = scale
    }

    func textViewDidChangeSelection(_ notification: Notification) {
      guard !applying, let position = placeCaret() else { return }
      if parent.activeLine != position.line {
        parent.activeLine = position.line
        if parent.document.focusMode {
          restyle(selection: textView.selectedRange(), activeLine: position.line)
        }
      }
      publishElementMenuAnchor()
    }

    override func edit(_ range: NSRange, _ replacement: String) {
      if waits(range, replacement) { return }
      make(parent.view.screenplayTyping(in: text, range: range, replacement: replacement))
    }

    func textView(_ textView: NSTextView, doCommandBy commandSelector: Selector) -> Bool {
      if parent.client.does(commandSelector, of: textView, caret: caret, in: parent.view) {
        return true
      }
      if commandSelector == #selector(NSResponder.insertTab(_:)) {
        advance(tab: true)
        return true
      }
      if commandSelector == #selector(NSResponder.insertNewline(_:)) {
        insertNewline()
        return true
      }
      return false
    }

    private var structureKey: String {
      let doc = parent.structure.document
      return "\(doc.file.fileId):\(doc.file.revision):\(doc.sidecarRevision):"
        + "\(parent.structure.elements.count):\(parent.structure.variants.count)"
    }

    private func styleKey(activeLine: UInt32, theme: TerminalColorTheme) -> StyleKey {
      StyleKey(
        source: text.source, firstLine: text.firstLine, structureKey: structureKey,
        assumedKinds: assumedKinds, activeLine: parent.document.focusMode ? activeLine : nil,
        focusMode: parent.document.focusMode, theme: theme)
    }

    private func cachedRanges() -> (
      elements: [(kind: ScreenplayElementKind, range: NSRange)], variants: [NSRange]
    ) {
      let key = RangeKey(
        source: text.source, firstLine: text.firstLine, structureKey: structureKey,
        assumedKinds: assumedKinds)
      if cachedRangeKey != key {
        cachedElementRanges = text.elementRanges(in: parent.structure, assumed: assumedKinds)
        cachedVariantRanges = text.variantRanges(in: parent.structure)
        cachedRangeKey = key
      }
      return (cachedElementRanges, cachedVariantRanges)
    }

    private func advance(tab: Bool) {
      let line = caretLine
      let kind = assumedKinds.kind(at: line, in: parent.structure) ?? .action
      make(
        parent.view.screenplayAdvance(
          in: text, cursor: textView.selectedRange().location, kind: kind, tab: tab))
    }

    private func insertNewline() {
      let line = caretLine
      let kind = assumedKinds.kind(at: line, in: parent.structure) ?? .action
      make(
        parent.view.screenplayReturn(
          in: text, selection: textView.selectedRange(), kind: kind))
    }

    private func apply(_ request: ScreenplayEditRequest) {
      if parent.client.keeps({ [weak self] in self?.apply(request) }, for: caret) { return }
      let line = text.contentRange(atLocation: textView.selectedRange().location)
      make(
        parent.view.screenplayLine(in: text, range: line, words: request.text, as: request.kind))
    }

    private func make(_ edit: ScreenplayTypingEdit?) {
      guard let edit, parent.client.type(edit, in: &text, caret: caret, of: parent.view.file.fileId)
      else { return }
      assumedKinds.apply(.localEdit(edit.wireEdit))
      if let kind = edit.assumedKind { assumedKinds.assume(kind, at: edit.activeLine) }
      parent.onEditingActivity()
      parent.activeLine = edit.activeLine
      pageView?.replaceText {
        applyLocalReplacement(edit.range, with: edit.wireEdit.text)
        restyle(selection: NSRange(location: edit.cursor, length: 0), activeLine: edit.activeLine)
      }
      textView.scrollRangeToVisible(textView.selectedRange())
    }

    private func applyLocalReplacement(_ range: NSRange, with replacement: String) {
      guard let storage = textView.textStorage, NSMaxRange(range) <= storage.length else { return }
      applying = true
      storage.replaceCharacters(in: range, with: replacement)
      applying = false
    }

    private func render(
      selection: NSRange, page: FileReadResult? = nil, landing: NSRange? = nil
    ) {
      applying = true
      let clamped = text.clamped(selection)
      let activeLine = caret.away?.line ?? text.line(utf16Offset: clamped.location)
      let ranges = cachedRanges()
      let styled = ScreenplayStyle.attributed(
        text, activeLine: activeLine, focus: parent.document.focusMode,
        elements: ranges.elements, variants: ranges.variants)
      renderedStyleKey = styleKey(
        activeLine: activeLine, theme: SoyehtThemeStore.shared.activeTheme)
      pageView?.replaceText(with: page, landing: landing) {
        textView.textStorage?.setAttributedString(styled)
        textView.setSelectedRange(clamped)
        ensurePageLayout()
      }
      textView.needsDisplay = true
      applying = false
      showCaretLine(in: parent.$activeLine)
      publishElementMenuAnchor(deferred: true)
    }

    private func restyle(selection: NSRange, activeLine: UInt32) {
      guard let storage = textView.textStorage, storage.string == text.source else {
        render(selection: selection)
        return
      }
      let key = styleKey(activeLine: activeLine, theme: SoyehtThemeStore.shared.activeTheme)
      let ranges = cachedRanges()
      let styled = ScreenplayStyle.attributed(
        text, activeLine: activeLine, focus: parent.document.focusMode,
        elements: ranges.elements, variants: ranges.variants)
      renderedStyleKey = key
      applying = true
      pageView?.replaceText { restyle(storage, as: styled, selection: selection) }
      textView.needsDisplay = true
      applying = false
      publishElementMenuAnchor(deferred: true)
    }

    private func restyle(
      _ storage: NSTextStorage, as styled: NSAttributedString, selection: NSRange
    ) {
      storage.beginEditing()
      if storage.length > 0 {
        storage.setAttributes([:], range: NSRange(location: 0, length: storage.length))
        styled.enumerateAttributes(
          in: NSRange(location: 0, length: styled.length), options: []
        ) { attributes, range, _ in
          storage.setAttributes(attributes, range: range)
        }
      }
      storage.endEditing()
      textView.setSelectedRange(text.clamped(selection))
      ensurePageLayout()
    }

    private func ensurePageLayout() {
      guard let layout = textView.layoutManager, let container = textView.textContainer else {
        return
      }
      if let storage = textView.textStorage, storage.length > 0 {
        layout.invalidateLayout(
          forCharacterRange: NSRange(location: 0, length: storage.length),
          actualCharacterRange: nil)
      }
      layout.ensureLayout(for: container)
    }

    private func hover(at point: NSPoint) {
      guard let container = textView.textContainer, let layout = textView.layoutManager else {
        return
      }
      let containerPoint = NSPoint(
        x: point.x - textView.textContainerOrigin.x,
        y: point.y - textView.textContainerOrigin.y)
      // Beside the text is still on the line: that is where its mark is, for the person to click.
      let used = layout.usedRect(for: container)
      guard used.minY <= containerPoint.y, containerPoint.y < used.maxY else {
        parent.hoveredLine = nil
        return
      }
      let glyph = layout.glyphIndex(for: containerPoint, in: container)
      let character = layout.characterIndexForGlyph(at: glyph)
      guard let position = text.position(utf16Offset: character),
        ScreenplayInteraction.variants(at: position.line, in: parent.structure) != nil
      else {
        parent.hoveredLine = nil
        return
      }
      let rect = layout.lineFragmentRect(forGlyphAt: glyph, effectiveRange: nil)
      parent.hoveredLine = position.line
      parent.hoverY =
        (rect.midY + textView.textContainerOrigin.y - visibleText.minY) * CGFloat(parent.scale)
    }

    @objc private func viewportDidScroll(_ notification: Notification) {
      publishElementMenuAnchor()
      pager.needsPage()
    }

    /// What is on screen, in the text view's own coordinates.
    private var visibleText: NSRect { pageView?.visibleText ?? textView.visibleRect }

    private func publishElementMenuAnchor(deferred: Bool = false) {
      if deferred {
        Task { @MainActor [weak self] in self?.publishElementMenuAnchor() }
        return
      }
      // The controls belong to the line of the caret.
      guard caret.away == nil else {
        hideInlineControls()
        return
      }
      let selection = textView.selectedRange()
      let raw = text.source as NSString
      guard selection.location != NSNotFound, selection.location <= raw.length else {
        hideInlineControls()
        return
      }
      let contentRange = text.contentRange(atLocation: selection.location)
      let lineText = raw.substring(with: contentRange)
      let showingElementMenu = MacPaneLayoutMetrics.chromePolicy.showsScreenplayElementMenu(
        lineText: lineText, selectionLength: selection.length)
      let currentLine = text.position(utf16Offset: selection.location)?.line ?? parent.activeLine
      let smartTypeKind =
        assumedKinds.kind(at: currentLine)
        ?? ScreenplayInteraction.suggestionKind(at: currentLine, in: parent.structure)
      let smartTypeSuggestions =
        showingElementMenu
        ? Array(
          ScreenplayInteraction.suggestions(
            for: smartTypeKind, prefix: lineText, in: parent.structure
          ).prefix(5))
        : []
      guard showingElementMenu || !smartTypeSuggestions.isEmpty,
        let layout = textView.layoutManager, let container = textView.textContainer
      else {
        hideInlineControls()
        return
      }
      layout.ensureLayout(for: container)
      let lineRect: NSRect
      if raw.length == 0 || (selection.location == raw.length && contentRange.length == 0) {
        lineRect = layout.extraLineFragmentRect
      } else {
        let character = min(selection.location, max(0, raw.length - 1))
        let glyph = layout.glyphIndexForCharacter(at: character)
        lineRect = layout.lineFragmentRect(forGlyphAt: glyph, effectiveRange: nil)
      }
      let visible = visibleText
      let scale = CGFloat(parent.scale)
      let pageWidth = CGFloat(parent.pageSize.width) * scale
      let caretX =
        (lineRect.minX + textView.textContainerOrigin.x - visible.minX) * scale
      let controlInset = CGFloat(PaneLayoutContentMetrics.screenplayInlineElementMenuInset)
      let controlGap = CGFloat(PaneLayoutContentMetrics.screenplayInlineControlGap)
      let menuWidth = CGFloat(PaneLayoutContentMetrics.screenplayInlineElementMenuWidth)
      let maximumStart = max(controlInset, pageWidth - menuWidth - controlInset)
      let controlStart = min(max(controlInset, caretX + controlGap), maximumStart)
      let y =
        (lineRect.midY + textView.textContainerOrigin.y - visible.minY) * scale
        + CGFloat(PaneLayoutContentMetrics.screenplayInlineAnchorClearance)
      let pageHeight = CGFloat(parent.pageSize.height) * scale
      guard y >= 0, y <= pageHeight else {
        hideInlineControls()
        return
      }
      parent.showingElementMenu = showingElementMenu
      parent.smartTypeKind = smartTypeKind
      parent.smartTypeSuggestions = smartTypeSuggestions
      parent.elementMenuAnchor = PaneLayoutPoint(
        x: controlStart,
        y: y)
    }

    private func hideInlineControls() {
      parent.elementMenuAnchor = nil
      parent.showingElementMenu = false
      parent.smartTypeSuggestions = []
    }

    private func configure(_ scroll: NSScrollView) {
      textView.configureWritingEditing(delegate: self)
      textView.documentEngine = parent.client
      textView.textContainerInset = NSSize(
        width: PaneLayoutContentMetrics.screenplayPageHorizontalInset, height: 58)
      textView.isVerticallyResizable = true
      textView.isHorizontallyResizable = false
      // The fixed page owns its text width. Letting the scroll view autoresize the document view
      // makes the first layout use the visible (scaled) width until a later interaction updates it.
      textView.autoresizingMask = []
      textView.textContainer?.widthTracksTextView = false
      textView.textContainer?.lineFragmentPadding = 0
      scroll.contentView.postsBoundsChangedNotifications = true
    }
  }
}

@MainActor final class ScreenplayTextView: WritingDocumentTextView {
  var hoverHandler: ((NSPoint) -> Void)?
  var hoverEnded: (() -> Void)?
  private var hoverArea: NSTrackingArea?

  override func updateTrackingAreas() {
    if let hoverArea { removeTrackingArea(hoverArea) }
    let area = NSTrackingArea(
      rect: bounds,
      options: [.activeInKeyWindow, .inVisibleRect, .mouseMoved, .mouseEnteredAndExited],
      owner: self)
    addTrackingArea(area)
    hoverArea = area
    super.updateTrackingAreas()
  }

  override func mouseMoved(with event: NSEvent) {
    hoverHandler?(convert(event.locationInWindow, from: nil))
    super.mouseMoved(with: event)
  }

  /// Over a mark drawn on the page the pointer has not left the page.
  override func mouseExited(with event: NSEvent) {
    if !visibleRect.contains(convert(event.locationInWindow, from: nil)) { hoverEnded?() }
    super.mouseExited(with: event)
  }
}

@MainActor private enum ScreenplayStyle {
  static func attributed(
    _ text: WritingViewportText, activeLine: UInt32, focus: Bool,
    elements: [(kind: ScreenplayElementKind, range: NSRange)], variants: [NSRange]
  ) -> NSAttributedString {
    let result = NSMutableAttributedString(
      string: text.source,
      attributes: [
        .font: MacTheme.screenplayNSFont(PaneLayoutContentMetrics.screenplayFontPointSize),
        .foregroundColor: NSColor(MacTheme.ink),
        .paragraphStyle: ScreenplayLineStyle.basePageParagraph(),
      ])
    let appearance = ScreenplayPageAppearance(
      boldFont: MacTheme.screenplayNSFont(
        PaneLayoutContentMetrics.screenplayFontPointSize, bold: true),
      secondaryInk: NSColor(MacTheme.secondary),
      hiddenMarkerFont: MacTheme.screenplayNSFont(ScreenplayLineStyle.hiddenMarkerFontSize),
      hiddenMarkerInk: NSColor(MacTheme.face))
    for (kind, range) in elements {
      let line = ScreenplayLineStyle(
        kind: kind, line: result.attributedSubstring(from: range).string)
      line.apply(to: result, range: range, appearance: appearance)
    }
    for range in variants {
      result.addAttributes(
        [
          .underlineStyle: NSUnderlineStyle.single.union(.patternDot).rawValue,
          .underlineColor: NSColor(MacTheme.accent),
        ], range: range)
    }
    if focus {
      for range in text.inactiveLineRanges(activeLine: activeLine) {
        result.addAttribute(.foregroundColor, value: NSColor(MacTheme.muted), range: range)
      }
    }
    return result
  }
}
