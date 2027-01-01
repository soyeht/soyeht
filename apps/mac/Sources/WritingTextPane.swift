import AppKit
import SoyehtClient
import SoyehtProtocol
import SwiftUI

struct WritingTextPane: View {
  @Bindable var client: EngineClient
  let pane: Pane
  let headerDrag: PaneHeaderDragConfiguration?
  let companionLinked: Bool
  let onSplit: (String, PaneSplitAxis) -> Void
  let layoutActionsDisabled: Bool
  @State private var selection: SoyehtProtocol.TextRange?
  @State private var selectedText: String?
  @State private var selectionGeometry: PaneLayoutRect?
  @State private var activeLine: UInt32 = 0
  @State private var destinationRequest: WritingDestinationRequest?
  @State private var destination = ""
  @State private var showingOptions = false
  @State private var clearPointerOpenedOptionsFocus = false
  @State private var chrome = WritingChromeModel()
  @Environment(\.askToClosePane) private var askToClosePane

  private var context: WritingPaneContext { WritingPaneContext(client: client, pane: pane) }

  var body: some View {
    WritingPaneChrome(
      chrome: chrome, context: context, footnote: context.footnote,
      discard: context.client.discardOffer(in: context.file),
      resolve: { size -> WritingResolvedPane<WritingDocument>? in
        guard let document = context.writing?.document,
          let plan = layoutPlan(size: size, document: document)
        else { return nil }
        return WritingResolvedPane(plan: plan, ready: document)
      },
      header: { writingHeader(document: $0) },
      surface: { plan, document in plannedSurface(plan: plan, document: document) }
    )
    .writingPaneLifecycle(context)
    .onChange(of: hasSelection) { _, value in
      chrome.send(.selectionChanged(value))
      if !value { selectionGeometry = nil }
    }
    .onChange(of: showingOptions) { _, value in chrome.send(.menuChanged(value)) }
    .onChange(of: destinationRequest != nil) { _, value in
      chrome.send(.popoverChanged(value))
    }
    .onChange(of: selectionGeometry == nil) { _, hidden in
      if hidden { destinationRequest = nil }
    }
  }

  private func layoutPlan(size: CGSize, document: WritingDocument) -> WritingLayoutPlan? {
    MacPaneLayoutMetrics.writingPlan(
      kind: .text, size: size, font: MacPaneLayoutMetrics.proseMetric(for: document.font),
      fullWidth: document.fullWidth, reviewVisible: context.file?.review != nil)
  }

  @ViewBuilder private func plannedSurface(
    plan: WritingLayoutPlan, document: WritingDocument
  ) -> some View {
    let file = context.file
    if let reviewRect = plan.reviewRect, let file {
      WritingTextReviewStrip(
        client: client, view: file, selectedPosition: selection?.start
      )
      .writingFrame(reviewRect)
    }
    if let file, file.viewport != nil,
      case .text(let textPlan) = plan.surface
    {
      WritingTextViewport(
        client: client, view: file, document: document,
        selection: $selection, selectedText: $selectedText, selectionGeometry: $selectionGeometry,
        activeLine: $activeLine, navigationTarget: client.editorNavigationTarget,
        onEditingActivity: { chrome.send(.edited) },
        onFormatShortcut: { kind, range, text in
          apply(kind, range: range, expectedText: text)
        }
      )
      .writingFrame(textPlan.columnRect)
      .clipShape(RoundedRectangle(cornerRadius: MacTheme.Radius.control))
      .accessibilityIdentifier("writing-text-column-\(pane.paneId)")
    } else if case .text(let textPlan) = plan.surface {
      WritingLoadState(context: context)
        .writingFrame(textPlan.columnRect)
    }
    if let selectionGeometry,
      let toolbarRect = selectionToolbarRect(selectionGeometry, plan: plan)
    {
      WritingSelectionToolbar(
        client: client,
        paneId: pane.paneId,
        actions: MacPaneLayoutMetrics.chromePolicy.plan(kind: .text, hasSelection: true)
          .selectionActions,
        connected: client.connected,
        destinationRequest: $destinationRequest, destination: $destination,
        openDestination: { kind in
          guard let target = formatTarget(range: nil) else { return nil }
          return WritingDestinationRequest(
            kind: kind, fileId: target.fileId, range: target.range,
            expectedText: target.expectedText)
        },
        apply: { kind, value in apply(kind, value: value) },
        formatDestination: { request, value in
          try await format(
            request.kind, value: value, fileId: request.fileId, range: request.range,
            expectedText: request.expectedText)
        }
      )
      .writingFrame(toolbarRect)
      .zIndex(2)
    }
  }

  private func writingHeader(document: WritingDocument?) -> some View {
    WritingChromeHeader(
      context: context, metadata: wordCountLabel,
      companionLinked: companionLinked, opacity: chrome.opacity,
      headerDrag: headerDrag,
      onHover: { chrome.send(.headerHoverChanged($0)) },
      trailing: {
        WritingOptionsButton(paneId: pane.paneId, name: "Writing") {
          if !showingOptions {
            clearPointerOpenedOptionsFocus = NSApp.currentEvent?.type == .leftMouseUp
          }
          showingOptions.toggle()
        }
        .popover(isPresented: $showingOptions, arrowEdge: .bottom) {
          if let document {
            writingOptions(document)
              .background(
                MacWindowReader { window in
                  guard clearPointerOpenedOptionsFocus, let window else { return }
                  window.makeFirstResponder(nil)
                  clearPointerOpenedOptionsFocus = false
                })
          }
        }
      }
    )
  }

  private func writingOptions(_ document: WritingDocument) -> some View {
    WritingOptionsMenu(
      name: "Writing", paneId: pane.paneId,
      groups: MacPaneLayoutMetrics.chromePolicy.plan(
        kind: .text, fullWidth: document.fullWidth
      ).menuGroups,
      connected: client.connected, layoutActionsDisabled: layoutActionsDisabled,
      skipsKeyboardFocus: false,
      dismiss: { showingOptions = false }, onSplit: onSplit,
      onClose: { askToClosePane(pane.paneId) },
      specific: { action in
        switch action {
        case .font:
          fontMenu(document)
        case .useFullWidth, .useReadingWidth:
          WritingOptionButton(
            action, paneId: pane.paneId, disabled: !client.connected, skipsKeyboardFocus: false
          ) {
            showingOptions = false
            context.setPreferences(fullWidth: action == .useFullWidth)
          }
        case .focusMode:
          WritingOptionButton(
            action, paneId: pane.paneId, title: action.title(focusMode: document.focusMode),
            active: document.focusMode, disabled: !client.connected, skipsKeyboardFocus: false
          ) {
            showingOptions = false
            context.setPreferences(focusMode: !document.focusMode)
          }
        default:
          EmptyView()
        }
      }
    )
  }

  private func fontMenu(_ document: WritingDocument) -> some View {
    Menu {
      ForEach(WritingDisplayText.fonts, id: \.rawValue) { font in
        Button {
          showingOptions = false
          context.setPreferences(font: font)
        } label: {
          let title = WritingDisplayText.fontName(font)
          if document.font == font { Label(title, systemImage: "checkmark") } else { Text(title) }
        }
      }
    } label: {
      WritingOptionLabel(
        title: WritingDisplayText.fontName(document.font),
        icon: WritingChromeAction.font.systemImage)
    }
    .menuStyle(.borderlessButton)
    .focusEffectDisabled()
    .disabled(!client.connected)
    .accessibilityLabel("Font: \(WritingDisplayText.fontName(document.font))")
    .accessibilityIdentifier(WritingChromeAction.font.accessibilityIdentifier(paneId: pane.paneId))
  }

  private var wordCountLabel: String? {
    guard let count = context.writing?.structure?.wordCount else { return nil }
    return WritingDisplayText.count(Int(count), kind: .word)
  }

  private var hasSelection: Bool {
    guard let selection else { return false }
    return selection.start.line != selection.end.line
      || selection.start.column != selection.end.column
  }

  private func selectionToolbarRect(
    _ localSelection: PaneLayoutRect, plan: WritingLayoutPlan
  ) -> PaneLayoutRect? {
    guard hasSelection, case .text(let textPlan) = plan.surface else { return nil }
    let selectionInSurface = PaneLayoutRect(
      origin: PaneLayoutPoint(
        x: textPlan.columnRect.origin.x + localSelection.origin.x,
        y: textPlan.columnRect.origin.y + localSelection.origin.y),
      size: localSelection.size)
    return MacPaneLayoutMetrics.chromePolicy.selectionToolbarRect(
      selection: selectionInSurface, within: plan.contentRect)
  }

  private func formatTarget(
    range explicitRange: SoyehtProtocol.TextRange?,
    expectedText explicitText: String? = nil
  ) -> (fileId: String, range: SoyehtProtocol.TextRange, expectedText: String?)? {
    guard let fileId = context.writing?.document.file.fileId,
      let range = explicitRange ?? selection,
      range.start.line != range.end.line || range.start.column != range.end.column
    else { return nil }
    return (fileId, range, explicitText ?? selectedText)
  }

  private func format(
    _ kind: WritingFormatKind, value: String? = nil,
    fileId: String, range: SoyehtProtocol.TextRange, expectedText: String?
  ) async throws {
    _ = try await client.formatWritingDocument(
      fileId: fileId, range: range, kind: kind, value: value, expectedText: expectedText)
  }

  private func apply(
    _ kind: WritingFormatKind, value: String? = nil,
    range explicitRange: SoyehtProtocol.TextRange? = nil,
    expectedText explicitText: String? = nil
  ) {
    guard let target = formatTarget(range: explicitRange, expectedText: explicitText) else {
      return
    }
    client.perform {
      try await format(
        kind, value: value, fileId: target.fileId, range: target.range,
        expectedText: target.expectedText)
    }
  }
}

private struct WritingDestinationRequest {
  let kind: WritingFormatKind
  let fileId: String
  let range: SoyehtProtocol.TextRange
  let expectedText: String?
}

/// The formats of the selected text, drawn from the selection actions of the chrome plan.
private struct WritingSelectionToolbar: View {
  let client: EngineClient
  let paneId: String
  let actions: [WritingChromeAction]
  let connected: Bool
  @Binding var destinationRequest: WritingDestinationRequest?
  @Binding var destination: String
  let openDestination: (WritingFormatKind) -> WritingDestinationRequest?
  let apply: (WritingFormatKind, String?) -> Void
  let formatDestination: @MainActor (WritingDestinationRequest, String) async throws -> Void
  @State private var destinationFailure = SheetFailure()
  /// Counts popover openings so an in-flight call closes only the form that asked.
  @State private var destinationOpening = 0
  @State private var applyingOpening: Int?
  /// Its keys work only in the pane that has the keyboard: a button behind another tab, or beside
  /// the pane typed in, would take them too.
  @Environment(\.paneKeyboard) private var keyboard

  var body: some View {
    HStack(spacing: WritingChromeMetrics.standard.toolbarGap) {
      ForEach(actions, id: \.rawValue) { action in
        control(action)
      }
    }
    .padding(.horizontal, WritingChromeMetrics.standard.toolbarHorizontalInset)
    .frame(
      width: WritingChromeMetrics.standard.toolbarSize.width,
      height: WritingChromeMetrics.standard.toolbarSize.height
    )
    .background(MacTheme.face, in: Capsule())
    .floatingHairline(in: Capsule())
    .accessibilityElement(children: .contain)
    .accessibilityLabel("Formatting selection")
    .accessibilityIdentifier("writing-selection-toolbar-\(paneId)")
    .disabled(!connected)
  }

  @ViewBuilder private func control(_ action: WritingChromeAction) -> some View {
    if let kind = action.directFormat {
      button(action) { apply(kind, nil) }
    } else if let kind = action.destinationFormat {
      button(action) {
        guard let request = openDestination(kind) else { return }
        destinationFailure.close()
        destinationOpening &+= 1
        destination = ""
        destinationRequest = request
      }
      // On the button that asks, so the arrow points at it.
      .popover(
        isPresented: Binding(
          get: { destinationRequest?.kind == kind },
          set: {
            if !$0, destinationRequest?.kind == kind {
              destinationFailure.close { destinationRequest = nil }
            }
          }),
        arrowEdge: .bottom
      ) {
        if let request = destinationRequest, request.kind == kind {
          destinationPopover(for: request, opening: destinationOpening)
        }
      }
    } else {
      Menu {
        ForEach(action.formatChoices, id: \.kind.rawValue) { choice in
          Button(choice.title) { apply(choice.kind, nil) }
        }
      } label: {
        icon(action)
      }
      .menuStyle(.borderlessButton)
      .menuIndicator(.hidden)
      .frame(
        width: WritingChromeMetrics.standard.toolbarButtonWidth,
        height: WritingChromeMetrics.standard.toolbarSize.height
      )
      .help(action.title())
      .accessibilityLabel(action.title())
      .accessibilityIdentifier(action.accessibilityIdentifier(paneId: paneId))
    }
  }

  private func button(_ action: WritingChromeAction, perform: @escaping () -> Void) -> some View {
    Button(action: perform) {
      icon(action)
    }
    .buttonStyle(.plain)
    .help(action.title())
    .accessibilityLabel(action.title())
    .accessibilityIdentifier(action.accessibilityIdentifier(paneId: paneId))
    .commandShortcut(keyboard.takes ? action.shortcutKey : nil)
  }

  private func icon(_ action: WritingChromeAction) -> some View {
    Image(systemName: action.systemImage)
      .font(
        .system(
          size: WritingChromeMetrics.standard.toolbarIconSize,
          weight: .semibold)
      )
      .foregroundStyle(MacTheme.ink)
      .frame(
        width: WritingChromeMetrics.standard.toolbarButtonWidth,
        height: WritingChromeMetrics.standard.toolbarSize.height
      )
      .contentShape(Rectangle())
      .help(action.title())
  }

  private func destinationPopover(
    for request: WritingDestinationRequest, opening: Int
  ) -> some View {
    let prompt = request.kind.destinationPrompt
    return VStack(alignment: .leading, spacing: MacTheme.Space.x10) {
      Text(prompt?.title ?? "")
        .font(MacTheme.ui(MacTheme.TypeScale.caption, weight: .bold))
      TextField(prompt?.placeholder ?? "", text: $destination)
        .textFieldStyle(.plain).font(MacTheme.mono(MacTheme.TypeScale.control))
        .floatingField()
        .keepsHostPathsOut(of: $destination, for: client)
      SheetFailureText(destinationFailure, style: MacTheme.agentConversation)
      HStack {
        Button("Cancel") { destinationFailure.close { destinationRequest = nil } }
          .buttonStyle(.floatingSecondary)
        Spacer()
        Button("Apply") { applyDestination(request, opening: opening) }
          .buttonStyle(.floatingPrimary)
          .disabled(destination.isEmpty || applyingOpening == opening)
      }
    }
    .padding(MacTheme.Space.x16).frame(width: 320).background(MacTheme.face)
    .onDisappear {
      if destinationRequest?.kind == request.kind { destinationFailure.close() }
    }
  }

  private func applyDestination(_ request: WritingDestinationRequest, opening: Int) {
    guard !destination.isEmpty, applyingOpening != opening else { return }
    let value = destination
    applyingOpening = opening
    destinationFailure.run(in: client) {
      do {
        try await formatDestination(request, value)
        if destinationOpening == opening, destinationRequest?.kind == request.kind {
          destinationFailure.close { destinationRequest = nil }
        }
      } catch {
        if applyingOpening == opening { applyingOpening = nil }
        throw error
      }
    }
  }
}

extension View {
  /// Binds Command and `key` to the view's action when there is a key.
  @ViewBuilder fileprivate func commandShortcut(_ key: Character?) -> some View {
    if let key {
      keyboardShortcut(KeyEquivalent(key), modifiers: .command)
    } else {
      self
    }
  }
}

private struct WritingTextReviewStrip: View {
  @Bindable var client: EngineClient
  let view: EditorFileView
  let selectedPosition: TextPosition?
  @State private var showingReview = false

  var body: some View {
    HStack(spacing: MacTheme.Space.x8) {
      Image(systemName: "person.crop.circle.badge.checkmark")
        .foregroundStyle(MacTheme.accent)
      Text("Agent changes ready to review")
        .font(MacTheme.ui(MacTheme.TypeScale.caption, weight: .bold))
        .lineLimit(1)
        .frame(maxWidth: .infinity, alignment: .leading)
      Button("Review") { showingReview = true }
        .buttonStyle(.paneSecondary)
        .accessibilityIdentifier("writing-review-\(view.file.fileId)")
    }
    .padding(.horizontal, MacTheme.Space.x10)
    .frame(height: PaneLayoutContentMetrics.textReviewHeight)
    .background(MacTheme.canvas)
    .popover(isPresented: $showingReview, arrowEdge: .bottom) {
      EditorAgentReviewBar(
        client: client, view: view, selectedPosition: selectedPosition
      )
      .padding(MacTheme.Space.x10)
      .frame(width: 680)
      .background(MacTheme.canvas)
    }
  }
}
