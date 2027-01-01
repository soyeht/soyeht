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
      switching: client.harnessSwitchStatus(paneId),
      preparingAttachments: attachments.isPreparing,
      hasAttachments: !attachments.items.isEmpty)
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
    .endsDictationUnderCover(dictation)
    #if os(macOS)
      .appSheet(isPresented: $showingRace) {
        if let workspaceId = pane?.workspaceId {
          HarnessRaceSheet(
            client: client, workspaceId: workspaceId, prompt: prompt, style: style,
            heightLimit: raceSheetHeightLimit, started: { prompt = "" })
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
      sendButton(controls)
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
      .onSubmit(submitIfReady)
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
  @ViewBuilder private func sendButton(_ controls: AgentComposerControls) -> some View {
    let makeButton = { (action: AgentComposerAction) in
      AgentComposerActionButton(
        action: action, style: style, send: submitIfReady, stop: { client.cancelAgent(paneId) })
    }
    #if os(iOS)
      makeButton(controls.touchAction).background {
        // Of two composers side by side, the one that is typed in.
        if focus.wrappedValue {
          Button("Send message", action: submitIfReady)
            .keyboardShortcut(.return, modifiers: .command)
            .disabled(!controls.canSend)
            .frame(width: 0, height: 0).opacity(0).accessibilityHidden(true)
        }
      }
    #else
      // Racing a prompt is the Mac's for now; the phone's composer is unchanged (contract 30).
      makeButton(controls.action).contextMenu {
        Button("Race this prompt…") { showingRace = true }
          .disabled(!controls.canRace)
      }
    #endif
  }

  #if os(macOS)
    private var raceSheetHeightLimit: Double? {
      guard let window = caret.fieldPlace?.window ?? NSApp.mainWindow else { return nil }
      let usable =
        Double(window.contentLayoutRect.size.height)
        - 2 * MacSheetLayoutMetrics.standard.windowInset
      return usable > 0 ? usable : nil
    }
  #endif

  private func submitIfReady() {
    guard controls.canSend else { return }
    submit()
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

#if os(macOS)
  /// A composer that was asked to take the keyboard back, and whether that is why it has it. It takes
  /// it a moment later, which is long when the app is busy; if it never does, a later click must not
  /// have its cursor moved. A field that takes the keyboard by itself selects all its text, and a
  /// click puts a cursor in it: that tells the two apart once the wait is over.
  struct ComposerReturn {
    private var asked: UUID?
    private var overdue = false

    mutating func ask() -> UUID {
      let request = UUID()
      (asked, overdue) = (request, false)
      return request
    }

    mutating func waited(for request: UUID) {
      if asked == request { overdue = true }
    }

    /// The field has the keyboard. Answers the request, if there is one.
    mutating func took(wholeDraftSelected: Bool, hasPlacedCursor: Bool) -> Bool {
      defer { asked = nil }
      // A click was first, and its cursor stays.
      guard asked != nil, !hasPlacedCursor else { return false }
      return !overdue || wholeDraftSelected
    }
  }
#endif

/// The composer's cursor, where dictation inserts its transcript. The selection-aware text
/// field exists from macOS 15 and iOS 18; earlier systems append at the end.
@MainActor @Observable final class AgentComposerCaret {
  /// What SwiftUI is given to draw, a `TextSelection`.
  private var selection: Any?
  /// Where it was when the person went to another pane, for as long as the field stays drawn.
  @ObservationIgnored private var kept: Int?
  #if os(macOS)
    /// Lies behind the field, and tells it from every other field of the window.
    @ObservationIgnored weak var fieldPlace: NSView?
    /// Where the cursor of the field is, in UTF-16: as it was placed, or as the field last said while
    /// it had the keyboard.
    @ObservationIgnored private var seen: Int?
    /// The place given back in this turn of the main queue, which the field need not show yet, and
    /// the draft it is in.
    @ObservationIgnored private var given: (offset: Int, text: String)?
  #endif

  func textField(text: Binding<String>) -> some View {
    field(text: text)
      #if os(macOS)
        .background(ComposerFieldPlace(caret: self))
      #endif
  }

  @ViewBuilder private func field(text: Binding<String>) -> some View {
    if #available(macOS 15, iOS 18, *) {
      TextField("", text: text, selection: binding(for: text), axis: .vertical)
    } else {
      TextField("", text: text, axis: .vertical)
    }
  }

  /// Forgets the cursor: a field drawn again starts without one.
  func reset() {
    (selection, kept) = (nil, nil)
    #if os(macOS)
      (seen, given) = (nil, nil)
    #endif
  }

  /// One passed over keeps the place it had: its field, which has no keyboard, may say another.
  func keep(in text: String) {
    guard kept == nil else { return }
    kept = offset(in: text)
    #if os(macOS)
      selection = nil
      given = nil
    #endif
  }

  #if os(macOS)
    /// The cursor of the field, in UTF-16, while the field has the keyboard.
    private var cursor: Int? { editor.map { NSMaxRange($0.selectedRange()) } }

    /// Whether the field already has the window's keyboard.
    var hasKeyboard: Bool { editor != nil }

    /// Whether the field has the keyboard and all of its text, which is not empty, is selected.
    var selectsAll: Bool {
      guard let editor, !editor.string.isEmpty else { return false }
      return editor.selectedRange().length == editor.string.utf16.count
    }

    /// Whether the field has the keyboard and a cursor of its own, as a click leaves it.
    var hasPlacedCursor: Bool {
      guard let editor, !editor.string.isEmpty else { return false }
      return editor.selectedRange().length != editor.string.utf16.count
    }

    /// The composer has the keyboard back, and its cursor goes to `offset`. SwiftUI puts `selection`
    /// into the field only when it draws; until then a key would be typed, and `keep` would read, where
    /// taking the keyboard left the cursor. So it is put there at once, as a click would, and again
    /// a turn later: the field can take the keyboard, and select its text, after this is told.
    func giveBack(_ offset: Int, in text: String) {
      guard !text.isEmpty, offset <= text.count else { return }
      place(at: offset, in: text)
      given = (offset, text)
      put(offset, in: text)
      DispatchQueue.main.async { [weak self] in self?.settle(offset, in: text) }
    }

    private func settle(_ offset: Int, in text: String) {
      guard given?.offset == offset, given?.text == text else { return }
      given = nil
      put(offset, in: text)
    }

    /// Not once the person has typed: the cursor is where that left it.
    private func put(_ offset: Int, in text: String) {
      guard let editor, editor.string == text else { return }
      editor.setSelectedRange(NSRange(location: text.prefix(offset).utf16.count, length: 0))
    }

    /// SwiftUI also gives a field the selection of other texts of the app, which can fit in this one,
    /// and would draw it here. So `said` only says that a cursor moved, and the field where this one
    /// is; while the field has no keyboard, or a place is being given back, nothing did.
    @available(macOS 15, *)
    private func takeOwn(_ said: TextSelection?, in text: String) {
      guard let editor else { return }
      let shown = editor.string == text
      if shown, given?.text == text { return }
      let range = editor.selectedRange()
      seen = NSMaxRange(range)
      // With a key on its way to the draft, the place in the draft is not known yet.
      guard shown, editor.selectedRanges.count == 1, let own = Range(range, in: text) else {
        selection = said
        return
      }
      // SwiftUI's own value stays as it is: it can say at which end of a wrapped line the cursor is.
      let places = [own, Range(range, in: editor.string) ?? own]
      let isOwn = { (selection: TextSelection?) in
        places.contains { selection?.indices == TextSelection.Indices.selection($0) }
      }
      if isOwn(said) {
        selection = said
      } else if !isOwn(selection as? TextSelection) {
        selection =
          own.isEmpty
          ? TextSelection(insertionPoint: own.lowerBound) : TextSelection(range: own)
      }
    }

    /// What the field is typed into while it has the keyboard. An overlay can lie over it with a
    /// field of its own.
    private var editor: NSTextView? {
      guard let fieldPlace, let window = fieldPlace.window, window.panesTakeKeys,
        let editor = window.firstResponder as? NSTextView, editor.isFieldEditor
      else { return nil }
      let typedIn = editor.delegate as? NSView ?? editor.superview ?? editor
      let frame = typedIn.convert(typedIn.bounds, to: fieldPlace)
      guard fieldPlace.bounds.contains(CGPoint(x: frame.midX, y: frame.midY)) else { return nil }
      return editor
    }
  #endif

  /// The place kept, once.
  func takeKept() -> Int? {
    defer { kept = nil }
    return kept
  }

  func offset(in text: String) -> Int? {
    #if os(macOS)
      if let given, given.text == text { return given.offset }
      if fieldPlace != nil {
        let place = (cursor ?? seen).flatMap { Range(NSRange(location: 0, length: $0), in: text) }
        return place.map { text.distance(from: $0.lowerBound, to: $0.upperBound) }
      }
    #endif
    guard #available(macOS 15, iOS 18, *), let selection = selection as? TextSelection,
      case .selection(let range) = selection.indices,
      range.upperBound == text.endIndex || text.indices.contains(range.upperBound)
    else { return nil }
    return text.distance(from: text.startIndex, to: range.upperBound)
  }

  func place(at offset: Int, in text: String) {
    guard #available(macOS 15, iOS 18, *), offset <= text.count else { return }
    selection = TextSelection(insertionPoint: text.index(text.startIndex, offsetBy: offset))
    #if os(macOS)
      seen = text.prefix(offset).utf16.count
    #endif
  }

  /// The stored selection, or none once the text is empty. Sending clears the prompt while the
  /// field still holds the caret of the sent text, and SwiftUI stops the app when it is handed
  /// an index past the end of the new text.
  @available(macOS 15, iOS 18, *)
  func selection(in text: String) -> TextSelection? {
    guard !text.isEmpty else {
      selection = nil
      #if os(macOS)
        // Nor is the next text, which may come while the field has no keyboard, the one it was in.
        seen = nil
      #endif
      return nil
    }
    return selection as? TextSelection
  }

  @available(macOS 15, iOS 18, *)
  private func binding(for text: Binding<String>) -> Binding<TextSelection?> {
    Binding(
      get: { self.selection(in: text.wrappedValue) },
      set: { self.take($0, in: text.wrappedValue) })
  }

  @available(macOS 15, iOS 18, *)
  func take(_ said: TextSelection?, in text: String) {
    #if os(macOS)
      if fieldPlace != nil { return takeOwn(said, in: text) }
    #endif
    selection = said
  }
}

#if os(macOS)
  private struct ComposerFieldPlace: NSViewRepresentable {
    let caret: AgentComposerCaret

    func makeNSView(context: Context) -> NSView { NSView() }

    func updateNSView(_ view: NSView, context: Context) { caret.fieldPlace = view }
  }
#endif
