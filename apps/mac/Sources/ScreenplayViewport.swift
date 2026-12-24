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
  @Binding var targetLine: UInt32?
  @Binding var editRequest: ScreenplayEditRequest?
  @Binding var hoveredLine: UInt32?
  @Binding var hoverY: CGFloat
  @Binding var elementMenuAnchor: PaneLayoutPoint?
  @Binding var showingElementMenu: Bool
  @Binding var smartTypeKind: ScreenplayElementKind
  @Binding var smartTypeSuggestions: [String]
  let onEditingActivity: () -> Void

  @MainActor final class Coordinator: NSObject, NSTextViewDelegate, WritingViewportCoordinator {
    var parent: ScreenplayViewport
    private let textView = ScreenplayTextView(usingTextLayoutManager: false)
    private let caret = EditorCaretKeeper()
    private let pager = EditorPager()
    private var pageView: WritingPageView?
    private var text = WritingViewportText()
    private var renderedTheme: TerminalColorTheme?
    private var applying = false
    private var appliedRequest: UUID?
    private weak var scrollView: NSScrollView?

    init(_ parent: ScreenplayViewport) { self.parent = parent }

    func makeScrollView() -> NSScrollView {
      let scroll = NSScrollView.writingScrollView()
      configure(scroll)
      pageView = WritingPageView(holding: textView, in: scroll, followsWidth: false)
      textView.onClick = { [weak self] in self?.placeCaret() }
      textView.onCompose = { [weak self] in
        guard let self else { return false }
        return parent.client.keeps({}, for: caret)
      }
      textView.onComposed = { [weak self] in
        Task { if let self, let scroll = self.scrollView { self.update(scroll) } }
      }
      pager.shown = { [weak self] in
        self.flatMap { $0.pageView?.shown(of: $0.parent.view, as: $0.text) }
      }
      textView.onCopy = { [weak self] in
        guard let self else { return }
        parent.client.didCopy(
          textView.selectedRange(), of: text, in: parent.view.file.fileId)
      }
      NotificationCenter.default.addObserver(
        self, selector: #selector(viewportDidScroll(_:)),
        name: NSView.boundsDidChangeNotification, object: scroll.contentView)
      scrollView = scroll
      applyPageGeometry(scroll)
      return scroll
    }

    func update(_ scrollView: NSScrollView) {
      // Text being composed is not in the page: the update waits for the end of the composition.
      guard let viewport = parent.view.viewport, !textView.hasMarkedText() else { return }
      textView.follow(parent.view)
      pager.follow(viewport.file.fileId, in: parent.client)
      applyPageGeometry(scrollView)
      let taken = text.take(
        parent.view, selection: textView.selectedRange(),
        target: parent.client.editorNavigationTarget, caret: caret, in: parent.client)
      let landing = text.landing() ? taken : nil
      if taken != nil || renderedTheme != SoyehtThemeStore.shared.activeTheme {
        renderedTheme = SoyehtThemeStore.shared.activeTheme
        render(
          selection: taken ?? textView.selectedRange(), page: taken == nil ? nil : viewport,
          landing: landing)
      } else if parent.activeLine != currentLine() || focusApplied != parent.document.focusMode {
        restyle(selection: text.clamped(textView.selectedRange()))
      }
      if let landing { textView.showLanding(landing) }
      if let request = parent.editRequest, request.id != appliedRequest {
        appliedRequest = request.id
        // Consume before applying so a remounted viewport can never replay this request.
        parent.editRequest = nil
        if ScreenplayInteraction.editRequestMatchesViewport(
          requestFileId: request.fileId, requestRevision: request.revision,
          viewportFileId: parent.view.file.fileId,
          viewportRevision: parent.view.file.revision)
        {
          apply(request)
        }
      }
      if let line = parent.targetLine, line >= viewport.fromLine, line < viewport.toLine {
        scroll(to: line)
        parent.targetLine = nil
      }
      textView.hoverHandler = { [weak self] point in self?.hover(at: point) }
      publishElementMenuAnchor(deferred: true)
      if text.holds(parent.view) { pager.drew(viewport) }
      pager.needsPage()
    }

    /// The person put the caret where the text view has it.
    private func placeCaret() {
      caret.placed(on: text.position(utf16Offset: textView.selectedRange().location)?.line)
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
      if !applying { placeCaret() }
      guard !applying, let position = text.position(utf16Offset: textView.selectedRange().location)
      else { return }
      if parent.activeLine != position.line {
        parent.activeLine = position.line
        restyle(selection: textView.selectedRange())
      }
      publishElementMenuAnchor()
    }

    func textView(
      _ textView: NSTextView, shouldChangeTextIn range: NSRange, replacementString: String?
    ) -> Bool {
      edit(range, replacementString ?? "")
      return false
    }

    private func edit(_ range: NSRange, _ replacement: String) {
      let again: EditorCaretKeeper.Key = { [weak self] in
        if let self { edit(textView.selectedRange(), replacement) }
      }
      if range == textView.selectedRange(), parent.client.keeps(again, for: caret) { return }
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
        advance(tab: false)
        return true
      }
      return false
    }

    private var focusApplied: Bool {
      guard let storage = textView.textStorage, storage.length > 0 else { return false }
      return storage.attribute(.screenplayFocus, at: 0, effectiveRange: nil) as? Bool ?? false
    }

    private func currentLine() -> UInt32 {
      caret.away?.line ?? text.line(utf16Offset: textView.selectedRange().location)
    }

    private func advance(tab: Bool) {
      let line = currentLine()
      let kind = ScreenplayInteraction.element(at: line, in: parent.structure)?.kind ?? .action
      make(
        parent.view.screenplayAdvance(
          in: text, cursor: textView.selectedRange().location, kind: kind, tab: tab))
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
      parent.onEditingActivity()
      parent.activeLine = edit.activeLine
      pageView?.replaceText {
        applyLocalReplacement(edit.range, with: edit.wireEdit.text)
        restyle(selection: NSRange(location: edit.cursor, length: 0))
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
      let styled = ScreenplayStyle.attributed(
        text, activeLine: parent.activeLine,
        focus: parent.document.focusMode, structure: parent.structure)
      pageView?.replaceText(with: page, landing: landing) {
        textView.textStorage?.setAttributedString(styled)
        textView.setSelectedRange(text.clamped(selection))
        ensurePageLayout()
      }
      textView.needsDisplay = true
      applying = false
      publishElementMenuAnchor(deferred: true)
    }

    private func restyle(selection: NSRange) {
      guard let storage = textView.textStorage, storage.string == text.source else {
        render(selection: selection)
        return
      }
      let styled = ScreenplayStyle.attributed(
        text, activeLine: parent.activeLine,
        focus: parent.document.focusMode, structure: parent.structure)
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
      guard layout.usedRect(for: container).contains(containerPoint) else { return }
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
        rect.midY + textView.textContainerOrigin.y - visibleText.minY
    }

    private func scroll(to line: UInt32) {
      guard let location = text.utf16Location(ofLine: line) else { return }
      textView.placeCaret(at: location)
      parent.activeLine = line
      publishElementMenuAnchor(deferred: true)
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
      let smartTypeKind = ScreenplayInteraction.suggestionKind(
        at: text.position(utf16Offset: selection.location)?.line ?? parent.activeLine,
        in: parent.structure)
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

@MainActor private final class ScreenplayTextView: HostFileTextView {
  var hoverHandler: ((NSPoint) -> Void)?
  private var hoverArea: NSTrackingArea?

  override func updateTrackingAreas() {
    if let hoverArea { removeTrackingArea(hoverArea) }
    let area = NSTrackingArea(
      rect: bounds, options: [.activeInKeyWindow, .inVisibleRect, .mouseMoved], owner: self)
    addTrackingArea(area)
    hoverArea = area
    super.updateTrackingAreas()
  }

  override func mouseMoved(with event: NSEvent) {
    hoverHandler?(convert(event.locationInWindow, from: nil))
    super.mouseMoved(with: event)
  }
}

@MainActor private enum ScreenplayStyle {
  static func attributed(
    _ text: WritingViewportText, activeLine: UInt32, focus: Bool,
    structure: WritingStructureResult
  ) -> NSAttributedString {
    let result = NSMutableAttributedString(
      string: text.source,
      attributes: [
        .font: MacTheme.screenplayNSFont(PaneLayoutContentMetrics.screenplayFontPointSize),
        .foregroundColor: NSColor(MacTheme.ink),
        .paragraphStyle: ScreenplayLineStyle.basePageParagraph(), .screenplayFocus: focus,
      ])
    let appearance = ScreenplayPageAppearance(
      boldFont: MacTheme.screenplayNSFont(
        PaneLayoutContentMetrics.screenplayFontPointSize, bold: true),
      secondaryInk: NSColor(MacTheme.secondary),
      hiddenMarkerFont: MacTheme.screenplayNSFont(ScreenplayLineStyle.hiddenMarkerFontSize),
      hiddenMarkerInk: NSColor(MacTheme.face))
    for (kind, range) in text.elementRanges(in: structure) {
      let line = ScreenplayLineStyle(
        kind: kind, line: result.attributedSubstring(from: range).string)
      line.apply(to: result, range: range, appearance: appearance)
    }
    for range in text.variantRanges(in: structure) {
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

extension NSAttributedString.Key {
  fileprivate static let screenplayFocus = NSAttributedString.Key("soyeht.screenplay.focus")
}
