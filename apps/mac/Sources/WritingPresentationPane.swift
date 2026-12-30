import AppKit
import SoyehtClient
import SoyehtProtocol
import SwiftUI

private struct PresentationReady {
  let file: EditorFileView
  let plan: WritingPresentationLayoutPlan
}

struct WritingPresentationPane: View {
  @Bindable var client: EngineClient
  @Environment(\.writingSlideShowAction) private var slideShow
  @Environment(\.writingSlideShowViewportRegistry) private var viewportRegistry
  let pane: Pane
  let headerDrag: PaneHeaderDragConfiguration?
  let companionLinked: Bool
  let onSplit: (String, PaneSplitAxis) -> Void
  let layoutActionsDisabled: Bool
  @State private var activeLine: UInt32 = 0
  @State private var showingOptions = false
  @State private var chrome = WritingChromeModel()
  @Environment(\.askToClosePane) private var askToClosePane

  private var context: WritingPaneContext { WritingPaneContext(client: client, pane: pane) }
  private var slides: [WritingSlide] { context.writing?.structure?.slides ?? [] }
  private var selectedSlide: UInt32 {
    WritingSlideSelection.selectedIndex(containing: activeLine, in: slides)
  }

  var body: some View {
    WritingPaneChrome(
      chrome: chrome, context: context, clipsPage: true, footnote: context.footnote,
      discard: context.client.discardOffer(in: context.file),
      pastLimits: context.pastLimits,
      resolve: { size -> WritingResolvedPane<PresentationReady>? in
        guard let document = context.writing?.document, let file = context.file,
          file.viewport != nil,
          let plan = layoutPlan(size: size, document: document),
          case .presentation(let presentationPlan) = plan.surface
        else { return nil }
        return WritingResolvedPane(
          plan: plan, ready: PresentationReady(file: file, plan: presentationPlan))
      },
      header: { _ in presentationHeader },
      surface: { _, ready in plannedSurface(presentationPlan: ready.plan, file: ready.file) }
    )
    .writingPaneLifecycle(context)
    .onChange(of: showingOptions) { _, value in
      chrome.send(.menuChanged(value))
    }
  }

  private func layoutPlan(
    size: CGSize, document: WritingDocument
  ) -> WritingLayoutPlan? {
    MacPaneLayoutMetrics.writingPlan(
      kind: .presentation, size: size, font: MacPaneLayoutMetrics.proseMetric(for: document.font))
  }

  @ViewBuilder private func plannedSurface(
    presentationPlan: WritingPresentationLayoutPlan, file: EditorFileView
  ) -> some View {
    if presentationPlan.navigation == .thumbnails {
      slideRail
        .writingFrame(presentationPlan.navigationRect)
        .accessibilityIdentifier("writing-presentation-slide-rail-\(pane.paneId)")
      WritingRailDivider(rail: presentationPlan.navigationRect)
    } else {
      slideNumberStrip
        .writingFrame(presentationPlan.navigationRect)
        .accessibilityIdentifier("writing-presentation-slide-numbers-\(pane.paneId)")
    }
    presentationStage(file)
      .writingFrame(presentationPlan.stageRect)
    footer
      .writingFrame(presentationPlan.footerRect)
  }

  private var presentationHeader: some View {
    WritingChromeHeader(
      context: context,
      metadata: context.writing?.structure.map {
        WritingDisplayText.count($0.slides.count, kind: .slide)
      },
      companionLinked: companionLinked, opacity: chrome.opacity,
      headerDrag: headerDrag,
      onHover: { chrome.send(.headerHoverChanged($0)) },
      trailing: {
        WritingOptionsButton(paneId: pane.paneId, name: "Presentation", skipsKeyboardFocus: true) {
          showingOptions.toggle()
        }
        .popover(isPresented: $showingOptions, arrowEdge: .bottom) {
          presentationOptions
        }
      })
  }

  private var presentationOptions: some View {
    WritingOptionsMenu(
      name: "Presentation", paneId: pane.paneId,
      groups: MacPaneLayoutMetrics.chromePolicy.plan(kind: .presentation).menuGroups,
      connected: client.connected, layoutActionsDisabled: layoutActionsDisabled,
      dismiss: { showingOptions = false }, onSplit: onSplit,
      onClose: { askToClosePane(pane.paneId) },
      specific: { action in
        if action == .present {
          WritingOptionButton(action, paneId: pane.paneId, disabled: slides.isEmpty) {
            showingOptions = false
            present()
          }
        }
      }
    )
  }

  private func present() {
    guard let fileId = context.writing?.document.file.fileId else { return }
    let viewportOffset = viewportRegistry?.capture(paneId: pane.paneId)
    let request = WritingSlideShowRequest(
      paneId: pane.paneId, fileId: fileId, initialIndex: Int(selectedSlide),
      slideCount: slides.count, viewportOffset: viewportOffset)
    Task { @MainActor in
      await Task.yield()
      slideShow(request)
    }
  }

  private var slideRail: some View {
    WritingRail(
      title: "SLIDES", count: slides.count, titleSize: MacTheme.TypeScale.micro,
      itemSpacing: MacTheme.Space.x10, contentInset: MacTheme.Space.x4,
      forcesOverlayScrollers: true
    ) {
      ForEach(slides, id: \.index) { slide in
        WritingSlideThumbnail(
          client: client, fileId: context.writing?.document.file.fileId, slide: slide,
          selected: slide.index == selectedSlide
        ) {
          select(slide)
        }
      }
    }
  }

  private var slideNumberStrip: some View {
    ScrollView(.horizontal) {
      HStack(spacing: MacTheme.Space.x6) {
        ForEach(slides, id: \.index) { slide in
          Button {
            select(slide)
          } label: {
            WritingSlideNumber(index: slide.index, selected: slide.index == selectedSlide)
          }
          .buttonStyle(.plain)
          .accessibilityLabel("Slide \(identifier: slide.index + 1)")
          .accessibilityIdentifier(
            "writing-presentation-slide-number-\(pane.paneId)-\(slide.index)")
        }
      }
      .fixedSize(horizontal: true, vertical: false)
      .padding(.horizontal, MacTheme.Space.x10)
      .forceEnclosingOverlayScrollers()
    }
    .scrollIndicators(.hidden)
    .background(MacTheme.face)
  }

  private func presentationStage(_ file: EditorFileView) -> some View {
    WritingPresentationViewport(
      client: client, view: file, activeLine: $activeLine,
      navigationTarget: client.editorNavigationTarget,
      paneId: pane.paneId, viewportRegistry: viewportRegistry,
      onEditingActivity: { chrome.send(.edited) }
    )
    .background(MacTheme.face)
    .clipShape(RoundedRectangle(cornerRadius: MacTheme.Radius.control))
    .overlay {
      RoundedRectangle(cornerRadius: MacTheme.Radius.control)
        .stroke(MacTheme.well, lineWidth: 1)
    }
    .accessibilityIdentifier("writing-presentation-stage-\(pane.paneId)")
  }

  private var footer: some View {
    HStack(spacing: MacTheme.Space.x8) {
      Image(systemName: "info.circle")
      Text(WritingDisplayText.presentationHint)
      Spacer()
      Text(WritingDisplayText.presentationFormat)
    }
    .font(MacTheme.ui(MacTheme.TypeScale.micro))
    .foregroundStyle(MacTheme.muted)
    .padding(.horizontal, MacTheme.Space.x12)
    .frame(height: PaneLayoutContentMetrics.presentationFooterHeight).background(MacTheme.face)
  }

  private func select(_ slide: WritingSlide) {
    context.jump(toLine: slide.startLine)
  }
}

/// The numbered disc of a slide, in the rail's thumbnail and in the narrow number strip.
private struct WritingSlideNumber: View {
  let index: UInt32
  let selected: Bool

  var body: some View {
    Text("\(identifier: index + 1)")
      .font(MacTheme.mono(MacTheme.TypeScale.micro, weight: .bold))
      .foregroundStyle(selected ? MacTheme.onAccent : MacTheme.secondary)
      .frame(width: 22, height: 22)
      .background(selected ? MacTheme.accent : MacTheme.well, in: Circle())
  }
}

private struct WritingSlideThumbnail: View {
  @Bindable var client: EngineClient
  let fileId: String?
  let slide: WritingSlide
  let selected: Bool
  let action: () -> Void

  var body: some View {
    Button(action: action) {
      VStack(alignment: .leading, spacing: MacTheme.Space.x6) {
        HStack(alignment: .top) {
          WritingSlideNumber(index: slide.index, selected: selected)
          Spacer()
          if !slide.imagePaths.isEmpty {
            Image(systemName: "photo").foregroundStyle(MacTheme.secondary)
          }
        }
        Text(WritingDisplayText.slideTitle(slide.heading))
          .font(MacTheme.ui(MacTheme.TypeScale.caption, weight: .bold))
          .foregroundStyle(MacTheme.ink).lineLimit(2)
        if let asset = slide.imagePaths.first, let fileId {
          WritingAssetImage(client: client, fileId: fileId, asset: asset)
            .frame(maxWidth: .infinity, minHeight: 34, maxHeight: 44)
        } else {
          Text(WritingDisplayText.slideNotes(slide.notes))
            .font(MacTheme.ui(MacTheme.TypeScale.micro))
            .foregroundStyle(MacTheme.muted).lineLimit(2)
        }
      }
      .padding(MacTheme.Space.x10)
      .frame(maxWidth: .infinity, minHeight: 100, alignment: .topLeading)
      .background(MacTheme.face, in: RoundedRectangle(cornerRadius: MacTheme.Radius.control))
      .overlay {
        RoundedRectangle(cornerRadius: MacTheme.Radius.control)
          .stroke(selected ? MacTheme.accent : MacTheme.well, lineWidth: selected ? 2 : 1)
      }
    }
    .buttonStyle(.plain)
  }
}

private struct WritingPresentationViewport: NSViewRepresentable {
  @Bindable var client: EngineClient
  let view: EditorFileView
  @Binding var activeLine: UInt32
  /// The jump the client holds: a new one draws the pane again.
  let navigationTarget: EditorNavigationTarget?
  let paneId: String
  let viewportRegistry: WritingPresentationViewportRegistry?
  let onEditingActivity: () -> Void

  func makeCoordinator() -> Coordinator { Coordinator(self) }
  func makeNSView(context: Context) -> NSScrollView {
    let scrollView = context.coordinator.makeScrollView()
    viewportRegistry?.attach(scrollView, paneId: paneId)
    return scrollView
  }
  func updateNSView(_ scrollView: NSScrollView, context: Context) {
    context.coordinator.parent = self
    viewportRegistry?.attach(scrollView, paneId: paneId)
    context.coordinator.redraw()
    context.coordinator.takeKeyboard(context.environment.paneKeyboard)
  }

  static func dismantleNSView(_ scrollView: NSScrollView, coordinator: Coordinator) {
    coordinator.parent.viewportRegistry?.detach(scrollView, paneId: coordinator.parent.paneId)
  }

  @MainActor final class Coordinator: WritingTextDelegate, WritingTextCoordinator {
    var parent: WritingPresentationViewport
    var client: EngineClient { parent.client }
    var file: EditorFileView { parent.view }
    let textView = WritingImagePasteTextView()
    let caret = EditorCaretKeeper()
    var text = WritingViewportText()
    private var renderedTheme: TerminalColorTheme?
    private var applying = false

    init(_ parent: WritingPresentationViewport) { self.parent = parent }

    func makeScrollView() -> NSScrollView {
      let scroll = NSScrollView.writingScrollView()
      scroll.documentView = textView
      configure()
      listen()
      return scroll
    }

    func redraw() {
      guard let (_, taken, landing) = takePage() else { return }
      // This pane does not page as it is scrolled, so it shows the page of the caret.
      if taken != nil { caret.bringBack() }
      if taken != nil || renderedTheme != SoyehtThemeStore.shared.activeTheme {
        renderedTheme = SoyehtThemeStore.shared.activeTheme
        render(selection: taken ?? textView.selectedRange())
      } else {
        showCaretLine(in: parent.$activeLine)
      }
      if let landing { textView.showLanding(landing) }
    }

    func textView(_ textView: NSTextView, doCommandBy selector: Selector) -> Bool {
      parent.client.does(selector, of: textView, caret: caret, in: parent.view)
    }

    func textViewDidChangeSelection(_ notification: Notification) {
      guard !applying, let position = placeCaret() else { return }
      parent.activeLine = position.line
    }

    override func edit(_ range: NSRange, _ replacement: String) {
      guard let change = type(replacement, over: range) else { return }
      parent.onEditingActivity()
      parent.activeLine =
        change.edit.range.start.line &+ UInt32(clamping: replacement.filter { $0 == "\n" }.count)
      applyEdit(
        range, replacement: replacement, selection: NSRange(location: change.cursor, length: 0))
      textView.scrollRangeToVisible(textView.selectedRange())
    }

    private func applyEdit(_ range: NSRange, replacement: String, selection: NSRange) {
      guard let storage = textView.textStorage else { return }
      let alreadyApplied = (storage.string as NSString).isEqual(to: text.source)
      guard alreadyApplied || NSMaxRange(range) <= storage.length else {
        render(selection: selection)
        return
      }
      applying = true
      storage.beginEditing()
      if !alreadyApplied {
        storage.replaceCharacters(in: range, with: replacement)
      }
      if (storage.string as NSString).isEqual(to: text.source) {
        let edited = NSRange(location: range.location, length: replacement.utf16.count)
        WritingPresentationStyle.styleLines(covering: edited, in: storage)
      } else {
        storage.setAttributedString(WritingPresentationStyle.attributed(text.source))
      }
      storage.endEditing()
      textView.setSelectedRange(text.clamped(selection))
      textView.needsDisplay = true
      applying = false
      showCaretLine(in: parent.$activeLine)
    }

    private func render(selection: NSRange) {
      applying = true
      textView.textStorage?.setAttributedString(WritingPresentationStyle.attributed(text.source))
      textView.setSelectedRange(text.clamped(selection))
      textView.needsDisplay = true
      applying = false
      showCaretLine(in: parent.$activeLine)
    }

    private func configure() {
      textView.configureWritingEditing(delegate: self, checksSpelling: false)
      textView.configureWritingColumn(inset: NSSize(width: 48, height: 36))
      acceptImages()
    }
  }
}

@MainActor private enum WritingPresentationStyle {
  static func attributed(_ source: String) -> NSAttributedString {
    let result = NSMutableAttributedString(string: source)
    styleLines(covering: NSRange(location: 0, length: result.length), in: result)
    return result
  }

  static func styleLines(covering edited: NSRange, in storage: NSMutableAttributedString) {
    let length = storage.length
    guard length > 0 else { return }
    let raw = storage.string as NSString
    let span = lineSpan(covering: edited, in: raw)
    storage.setAttributes(baseAttributes(), range: span)
    var lineStart = span.location
    let spanEnd = NSMaxRange(span)
    while lineStart <= spanEnd {
      let search = NSRange(location: lineStart, length: spanEnd - lineStart)
      let newline = raw.range(of: "\n", options: [], range: search)
      let lineEnd = newline.location == NSNotFound ? spanEnd : newline.location
      let lineRange = NSRange(location: lineStart, length: lineEnd - lineStart)
      let line = raw.substring(with: lineRange)
      if line.hasPrefix("#") {
        storage.addAttributes(
          [.foregroundColor: NSColor(MacTheme.accent), .font: MacTheme.monoNSFont(12, bold: true)],
          range: lineRange)
      } else if line.trimmingCharacters(in: .whitespaces) == "---" {
        storage.addAttribute(.foregroundColor, value: NSColor(MacTheme.muted), range: lineRange)
      } else if line.trimmingCharacters(in: .whitespaces).hasPrefix("![") {
        storage.addAttributes(
          [.foregroundColor: NSColor(MacTheme.success), .backgroundColor: NSColor(MacTheme.well)],
          range: lineRange)
      }
      if newline.location == NSNotFound { break }
      lineStart = NSMaxRange(newline)
    }
  }

  private static func lineSpan(covering range: NSRange, in raw: NSString) -> NSRange {
    let start = min(max(0, range.location), raw.length)
    let end = min(max(start, NSMaxRange(range)), raw.length)
    let before = raw.range(
      of: "\n", options: .backwards, range: NSRange(location: 0, length: start))
    let spanStart = before.location == NSNotFound ? 0 : NSMaxRange(before)
    let after = raw.range(
      of: "\n", options: [], range: NSRange(location: end, length: raw.length - end))
    let spanEnd = after.location == NSNotFound ? raw.length : after.location
    return NSRange(location: spanStart, length: spanEnd - spanStart)
  }

  private static func baseAttributes() -> [NSAttributedString.Key: Any] {
    let paragraph = NSMutableParagraphStyle()
    paragraph.minimumLineHeight = 23
    paragraph.maximumLineHeight = 23
    return [
      .font: MacTheme.monoNSFont(12), .foregroundColor: NSColor(MacTheme.ink),
      .paragraphStyle: paragraph,
    ]
  }
}
