import SoyehtProtocol
import SwiftUI

/// The approved composer (`DCzvR`, "Composer · APROVADO (Opção A)"): one flat card with the
/// message line on top and one control row below it: "+", harness ▾, model ▾, effort ▾ and
/// permission ▾ with no separators, then the context ring, the mic and send (stop while the
/// agent runs).
///
/// The row is `AgentComposerControls`, built from the pane's ACP options, so a harness shows
/// only the menus it advertises. What shows at which width is `AgentComposerRowPlan`: when the
/// row does not fit (an iPhone, a narrow pane) the model chip shortens and then selectors move
/// into a "more" menu, so no control is ever drawn over another.
struct AgentComposer<HarnessControl: View>: View {
  @Bindable var client: EngineClient
  let paneId: String
  let style: AgentConversationStyle
  @Binding var prompt: String
  let attachments: AgentComposerAttachments
  let focus: FocusState<Bool>.Binding
  let harnessControl: HarnessControl
  /// The engine connection; menus and send wait for it.
  let connected: Bool
  let submit: () -> Void
  /// The cursor. On the Mac the client holds it, so the view that gives the keyboard back to a
  /// reopened tab can place it; elsewhere two views can draw one pane, and each keeps its own.
  @State private var ownCaret = AgentComposerCaret()
  private var caret: AgentComposerCaret {
    #if os(macOS)
      client.drafts.caret(for: paneId)
    #else
      ownCaret
    #endif
  }
  @State private var dictation = DictationController(makeSession: {
    DictationEngineStore.shared.session()
  })
  @State private var slash = SlashCompletionState()
  @State private var chipWidths = AgentComposerChipWidths()
  #if os(macOS)
    @State private var showingRace = false
  #endif
  /// The control row is as tall as its text: at an accessibility text size it grows instead of
  /// clipping the chips.
  @ScaledMetric(relativeTo: .body) private var controlHeight = AgentComposerMetrics.controlHeight

  private var pane: Pane? { client.pane(paneId) }

  /// What the harness chip says, as the host's switch control draws it.
  private var harness: HarnessSwitchControl? {
    pane?.agent.map {
      HarnessSwitchModel.control(
        current: $0.harness, switchState: client.agentPanes[paneId]?.harnessSwitch,
        harnesses: client.harnesses, paneName: pane?.name)
    }
  }

  private var controls: AgentComposerControls {
    let agent = pane?.agent
    let usage = client.agentPanes[paneId]?.messages.reversed().lazy.compactMap(\.usage).first
    return AgentComposerControls(
      harnessName: harness?.title ?? "the agent", agent: agent, state: pane?.state, usage: usage,
      hasDraft: !prompt.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty,
      connected: connected,
      catalogue: agent.flatMap { client.agentCatalogues[$0.harness]?.models } ?? [],
      switching: client.harnessSwitchStatus(paneId))
  }

  var body: some View {
    let controls = controls
    VStack(alignment: .leading, spacing: AgentComposerMetrics.rowSpacing) {
      AgentComposerAttachmentRow(attachments: attachments, style: style)
      field(placeholder: controls.placeholder)
      GeometryReader { row in
        controlRow(
          controls,
          plan: .plan(
            rowWidth: row.size.width, chips: chipWidths.only(controls),
            hasContext: controls.showsContext))
      }
      .frame(height: controlHeight)
      .background(alignment: .leading) {
        AgentComposerChipRuler(controls: controls, style: style, widths: $chipWidths)
      }
    }
    .padding(.horizontal, PaneInteriorMetrics.cardPadding)
    .padding(.vertical, PaneInteriorMetrics.cardVerticalPadding)
    .paneInteriorFill(style.canvas, radius: PaneInteriorMetrics.composerRadius)
    .slashCompletionList(
      client: client, paneId: paneId, text: $prompt, state: slash, style: style,
      accept: acceptSlash
    )
    .onAppear { dictation.onTranscript = insert }
    .onDisappear { dictation.cancel() }
    #if os(macOS)
      .sheet(isPresented: $showingRace) {
        if let workspaceId = pane?.workspaceId {
          HarnessRaceSheet(
            client: client, workspaceId: workspaceId, prompt: prompt, style: style,
            started: { prompt = "" })
        }
      }
    #endif
  }

  private func controlRow(
    _ controls: AgentComposerControls, plan: AgentComposerRowPlan
  ) -> some View {
    HStack(spacing: AgentComposerMetrics.controlSpacing) {
      AgentAttachButton(attachments: attachments, style: style)
      chips(controls, plan: plan)
        .frame(maxWidth: .infinity, alignment: .leading)
        .frame(height: controlHeight)
      if plan.showsContext {
        AgentContextGauge(
          fraction: controls.contextFraction, percentage: controls.contextPercentage,
          style: style, showsPercentage: plan.showsContextPercentage
        )
        .fixedSize()
      }
      if plan.showsDictation {
        AgentDictationButton(dictation: dictation, style: style)
      }
      sendButton(controls.action)
    }
  }

  private func chips(
    _ controls: AgentComposerControls, plan: AgentComposerRowPlan
  ) -> some View {
    HStack(spacing: AgentComposerMetrics.controlSpacing) {
      harnessControl
        .environment(\.composerHarnessWidth, plan.harnessWidth)
        .environment(\.composerHarnessNaturalWidth, $chipWidths.harness)
      if let model = controls.model, !plan.overflow.contains(.model) {
        AgentConfigMenuChip(
          menu: model, enabled: controls.configurable, style: style,
          accessibilityName: AgentComposerSelector.model.title, dropsProvider: true,
          width: plan.modelWidth, select: { select($0, in: model) })
      }
      if let effort = controls.effort, !plan.overflow.contains(.effort) {
        AgentConfigMenuChip(
          menu: effort, enabled: controls.configurable, style: style,
          accessibilityName: AgentComposerSelector.effort.title,
          select: { select($0, in: effort) })
      }
      if let modes = controls.permission, !plan.overflow.contains(.permission) {
        AgentPermissionModeMenu(
          modes: modes, enabled: controls.configurable, style: style,
          select: { client.setPermissionMode(paneId, to: $0) })
      }
      if !plan.overflow.isEmpty {
        AgentComposerMoreMenu(
          selectors: plan.overflow, controls: controls, style: style,
          select: { select($0, in: $1) },
          selectMode: { client.setPermissionMode(paneId, to: $0) })
      }
    }
  }

  /// AppKit draws a plain field's own placeholder in the system color, so the placeholder is
  /// drawn here in the palette's secondary ink instead.
  private func field(placeholder: String) -> some View {
    caret.textField(text: $prompt)
      .overlay(alignment: .topLeading) {
        if prompt.isEmpty {
          Text(placeholder).foregroundStyle(style.secondary)
            .lineLimit(1).truncationMode(.tail)
            .allowsHitTesting(false).accessibilityHidden(true)
        }
      }
      .accessibilityLabel(placeholder)
      .keepsHostPathsOut(of: $prompt, for: client) { attachments.attach(urls: $0) }
      .lineLimit(1...6).textFieldStyle(.plain).font(style.bodyFont)
      .foregroundStyle(style.ink).focused(focus)
      .onSubmit(submit)
      .onKeyPress(.tab, phases: .down) { press in
        guard press.modifiers.contains(.shift) else { return .ignored }
        client.cyclePermissionMode(paneId)
        return .handled
      }
      .slashCompletionKeys(
        client: client, paneId: paneId, text: $prompt, state: slash, accept: acceptSlash
      )
      #if os(macOS)
        .modifier(AgentComposerPaste(isFocused: focus.wrappedValue, attachments: attachments))
      #endif
  }

  /// On a paired device Return adds a line to the multi-line prompt, so Command-Return
  /// sends from a hardware keyboard. The Mac keeps Return to send.
  @ViewBuilder private func sendButton(_ action: AgentComposerAction) -> some View {
    let button = AgentComposerActionButton(
      action: action, style: style, send: submit, stop: { client.cancelAgent(paneId) }
    )
    #if os(iOS)
      button.keyboardShortcut(.return, modifiers: .command)
    #else
      // Racing a prompt is the Mac's for now; the phone's composer is unchanged (contract 30).
      button.contextMenu {
        Button("Race this prompt…") { showingRace = true }
          .disabled(!connected || prompt.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
      }
    #endif
  }

  private func select(_ value: String, in menu: AgentConfigMenu) {
    client.setAgentConfig(paneId, configId: menu.configId, value: .v0(value))
  }

  /// Puts the chosen "/" entry in the field with the caret after it, ready for arguments.
  private func acceptSlash(_ suggestion: SlashSuggestion) {
    let result = SlashCatalog.accept(suggestion)
    prompt = result.text
    caret.place(at: result.cursor, in: result.text)
    focus.wrappedValue = true
  }

  private func insert(_ transcript: String) {
    let result = DictationInsertion.insert(transcript, into: prompt, at: caret.offset(in: prompt))
    prompt = result.text
    caret.place(at: result.cursor, in: result.text)
    focus.wrappedValue = true
  }
}

/// The composer's cursor, where dictation inserts its transcript. The selection-aware text
/// field exists from macOS 15 and iOS 18; earlier systems append at the end.
@MainActor @Observable final class AgentComposerCaret {
  private var selection: Any?
  /// Where it was when the person went to another pane, for as long as the field stays drawn.
  @ObservationIgnored private var kept: Int?

  @ViewBuilder func textField(text: Binding<String>) -> some View {
    if #available(macOS 15, iOS 18, *) {
      TextField("", text: text, selection: binding(for: text), axis: .vertical)
    } else {
      TextField("", text: text, axis: .vertical)
    }
  }

  /// Forgets the cursor: a field drawn again starts without one.
  func reset() { (selection, kept) = (nil, nil) }

  /// One passed over keeps the place it had: its field, which has no keyboard, may say another.
  func keep(in text: String) { if kept == nil { kept = offset(in: text) } }

  /// The place kept, once.
  func takeKept() -> Int? {
    defer { kept = nil }
    return kept
  }

  func offset(in text: String) -> Int? {
    guard #available(macOS 15, iOS 18, *), let selection = selection as? TextSelection,
      case .selection(let range) = selection.indices,
      range.upperBound == text.endIndex || text.indices.contains(range.upperBound)
    else { return nil }
    return text.distance(from: text.startIndex, to: range.upperBound)
  }

  func place(at offset: Int, in text: String) {
    guard #available(macOS 15, iOS 18, *), offset <= text.count else { return }
    selection = TextSelection(insertionPoint: text.index(text.startIndex, offsetBy: offset))
  }

  /// The stored selection, or none once the text is empty. Sending clears the prompt while the
  /// field still holds the caret of the sent text, and SwiftUI stops the app when it is handed
  /// an index past the end of the new text.
  @available(macOS 15, iOS 18, *)
  func selection(in text: String) -> TextSelection? {
    guard !text.isEmpty else {
      selection = nil
      return nil
    }
    return selection as? TextSelection
  }

  @available(macOS 15, iOS 18, *)
  private func binding(for text: Binding<String>) -> Binding<TextSelection?> {
    Binding(
      get: { self.selection(in: text.wrappedValue) },
      set: { self.selection = $0 })
  }
}
