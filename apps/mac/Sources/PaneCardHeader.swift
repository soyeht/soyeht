import SoyehtClient
import SoyehtProtocol
import SwiftUI

/// The header of a terminal, agent or web pane: its state dot, name, the agent's ticker (or the
/// terminal's folder) and status, then three controls (split, a "…" menu and close), which a
/// narrow header folds into one menu (`PaneHeaderControls`).
struct PaneCardHeader: View {
  @Bindable var client: EngineClient
  let pane: Pane
  let cardWidth: CGFloat
  let companionLinked: Bool
  let interaction: PaneLayoutInteractionState?
  let dragConfiguration: PaneHeaderDragConfiguration?
  let capture: PaneExperimentCapture
  @Binding var showingAutomation: Bool
  @State private var confirmingKeep = false
  /// The choices of the "…" menu while it is open; the card draws it inside the window.
  @Binding var actionsMenu: [FloatingMenuChoice]?
  let onTasks: () -> Void
  let onSplit: (String, PaneSplitAxis) -> Void
  let onClose: (String) -> Void
  @State private var askingToStartOver = false

  var body: some View {
    let plan = MacPaneLayoutMetrics.paneHeader.plan(
      availableWidth: MacPaneLayoutMetrics.paneHeaderAvailableWidth(cardWidth: cardWidth),
      actionCount: actionCount,
      hasSummary: showsSummary, hasStatus: pane.mode == .agent,
      summaryIsOptional: pane.mode == .terminal,
      // A terminal's harness or size chip takes the place an agent's mode chip has.
      hasMode: showsModeChip || harness != nil || showsSizeChip)
    return content(plan: plan)
      .font(MacTheme.ui(MacTheme.TypeScale.control, weight: .medium))
      .foregroundStyle(MacTheme.secondary)
      .padding(.horizontal, MacTheme.Space.x12)
      .frame(height: PaneLayoutContentMetrics.genericPaneHeaderHeight)
      .contentShape(Rectangle())
      .paneInteriorSeparator(MacTheme.border)
      .paneHeaderDrag(dragConfiguration)
      .questionSheet(
        askingToStartOver ? .startingOver(about: pane.paneId) : nil
      ) { answer in
        askingToStartOver = false
        if answer == .confirm { client.startConversationOver(pane.paneId) }
      }
      .raceKeepConfirmation(isPresented: $confirmingKeep, plan: keepPlan) {
        guard let plan = client.raceKeepPlan(for: pane.paneId) else { return }
        Task { await client.keepRacePane(plan) }
      }
  }

  /// What keeping this pane of a harness race does to the others; none for a pane that is not in one.
  private var keepPlan: HarnessRace.KeepPlan? {
    pane.mode == .agent ? client.raceKeepPlan(for: pane.paneId) : nil
  }

  private func content(plan: PaneHeaderLayoutPlan) -> some View {
    HStack(spacing: MacTheme.Space.x7) {
      PaneStateDot(pane.state)
      Text(pane.name)
        .font(MacTheme.ui(MacTheme.TypeScale.body, weight: .heavy))
        .foregroundStyle(MacTheme.ink)
        .lineLimit(1).truncationMode(.tail).layoutPriority(3)
        .help(pane.name)
      // No view while no message is on screen, so an idle header gains no gap. The chip gives way
      // before the ticker does: it holds the lowest layout priority, so a narrow pane cuts it.
      if let flow = client.messageFlows.flow(for: pane.paneId) {
        AgentMessageFlowChip(flow: flow).layoutPriority(-1)
      }
      if companionLinked {
        Image(systemName: "link")
          .help("Linked writing companion")
          .accessibilityLabel("Linked writing companion")
          .accessibilityIdentifier("writing-companion-link-\(pane.paneId)")
      }
      if showsSummary, plan.showsSummary {
        summary
          .frame(maxWidth: plan.summaryMaximumWidth ?? .infinity)
          .clipped()
      } else {
        Spacer(minLength: MacTheme.Space.x2)
      }
      if pane.mode == .agent, plan.showsStatus {
        // Whole, never truncated: the plan reserves the widest status word.
        Text(statusText)
          .font(MacTheme.ui(MacTheme.TypeScale.small, weight: .semibold))
          .foregroundStyle(needsYou ? MacTheme.accent : MacTheme.secondary)
          .lineLimit(1).fixedSize(horizontal: true, vertical: false).layoutPriority(4)
      }
      if keepPlan != nil, plan.actionPlacement == .inline {
        RaceKeepButton { confirmingKeep = true }.layoutPriority(4)
      }
      if showsModeChip { PaneModeChip(client: client, paneId: pane.paneId) }
      if showsSizeChip { PaneSizeChip(client: client, paneId: pane.paneId) }
      if let harness { harnessChip(harness) }
      if plan.actionPlacement == .inline {
        inlineActions
      } else {
        compactActions
      }
    }
  }

  /// The harness a terminal pane runs; `nil` for a shell and for every other kind of pane.
  private var harness: TerminalHarnessBadge? { TerminalHarnessBadge(pane: pane) }

  private func harnessChip(_ harness: TerminalHarnessBadge) -> some View {
    Label(harness.title, systemImage: TerminalHarnessBadge.systemImage)
      .font(MacTheme.ui(MacTheme.TypeScale.small, weight: .semibold))
      .foregroundStyle(MacTheme.secondary)
      .lineLimit(1).truncationMode(.tail)
      .frame(
        maxWidth: CGFloat(PaneLayoutContentMetrics.genericPaneHeaderModeChipWidth),
        alignment: .leading
      )
      .fixedSize()
      .help(harness.help)
      .accessibilityLabel(harness.help)
      .accessibilityIdentifier("pane-header-harness-\(pane.paneId)")
  }

  /// An agent pane draws its ticker after the name and a terminal its folder.
  private var showsSummary: Bool { pane.mode == .agent || pane.mode == .terminal }

  /// Whether the agent announced a permission selector, so the header shows its mode.
  private var showsModeChip: Bool {
    pane.mode == .agent && PaneModeChip.isShown(client: client, paneId: pane.paneId)
  }

  /// Whether another device holds this terminal pane's size.
  private var showsSizeChip: Bool { client.paneSizeChip(for: pane.paneId) != nil }

  @ViewBuilder private var summary: some View {
    if pane.mode == .agent {
      AgentPaneTickerView(
        client: client, paneId: pane.paneId,
        font: MacTheme.ui(MacTheme.TypeScale.control, weight: .medium),
        timeFont: MacTheme.mono(MacTheme.TypeScale.small, weight: .medium),
        color: MacTheme.secondary
      )
    } else {
      let folder = PaneFolderText.display(
        cwd: pane.cwd, home: client.sharesHostFiles ? NSHomeDirectory() : nil)
      Text(verbatim: folder)
        .font(MacTheme.mono(MacTheme.TypeScale.small, weight: .medium))
        .foregroundStyle(MacTheme.secondary)
        .lineLimit(1).truncationMode(.head)
        .frame(maxWidth: .infinity, alignment: .leading)
        .help(pane.cwd)
        .accessibilityIdentifier("pane-folder-\(pane.paneId)")
    }
  }

  /// The agent asks for the person: the header's status word turns `accent`.
  private var needsYou: Bool {
    AgentHeaderStatus.needsYou(
      state: pane.state, asking: client.agentPanes.isAsking(pane.paneId))
  }

  /// The row's three controls: the split, a "…" menu with the rest, and close.
  @ViewBuilder private var inlineActions: some View {
    #if DEBUG
      captureFeedback
      if recordsExperiments { captureButton }
    #endif
    actionButton(PaneHeaderControls.split)
    actionsButton(controls.overflow, title: "More pane actions")
    actionButton(.close)
  }

  private func actionButton(_ action: PaneHeaderAction) -> some View {
    Button {
      perform(action)
    } label: {
      Image(systemName: action.systemImage)
    }
    .help(action.title)
    .accessibilityLabel(action.title)
    .accessibilityIdentifier(action.accessibilityIdentifier(paneId: pane.paneId))
    .disabled(isDisabled(action))
  }

  /// Every action in the one menu a narrow header folds them into.
  private var compactActions: some View { actionsButton(controls.actions, title: "Pane actions") }

  /// The "…" button: it opens the menu of `actions` in order, which the card draws over itself
  /// (`FloatingMenuOverlay`). A system menu or a popover is a window of its own, and one opened
  /// from a header in the window's right half ran past the window's edge and cut its rows.
  private func actionsButton(_ actions: [PaneHeaderAction], title: String) -> some View {
    Button {
      actionsMenu = actionsMenu == nil ? choices(for: actions) : nil
    } label: {
      Image(systemName: "ellipsis")
        .frame(width: PaneLayoutContentMetrics.genericPaneHeaderActionWidth)
    }
    .buttonStyle(.plain)
    // The loop panel covers the place of the menu, and holds text not yet applied.
    .disabled(showingAutomation)
    .help(title)
    .accessibilityLabel(title)
    .accessibilityIdentifier("pane-header-actions-\(pane.paneId)")
  }

  private func choices(for actions: [PaneHeaderAction]) -> [FloatingMenuChoice] {
    var choices: [FloatingMenuChoice] = []
    if keepPlan != nil {
      choices.append(
        FloatingMenuChoice("Keep this one") {
          actionsMenu = nil
          confirmingKeep = true
        })
    }
    #if DEBUG
      if recordsExperiments, actions == controls.actions {
        choices.append(
          FloatingMenuChoice(
            captureActionTitle, systemImage: captureSymbol,
            enabled: client.connected && !capture.inFlight
          ) {
            actionsMenu = nil
            capture.toggle(pane, client: client)
          })
      }
    #endif
    return choices
      + actions.map { action in
        FloatingMenuChoice(
          action.title, systemImage: action.systemImage,
          destructive: action == .close || action == .newConversation,
          enabled: !isDisabled(action)
        ) {
          actionsMenu = nil
          perform(action)
        }
      }
  }

  /// The icon actions this header shows (`PaneHeaderControls`).
  private var controls: PaneHeaderControls {
    PaneHeaderControls(mode: pane.mode, isAvatar: client.avatars.binding(of: pane) != nil)
  }

  private func perform(_ action: PaneHeaderAction) {
    switch action {
    case .loop: showingAutomation.toggle()
    case .newConversation: askingToStartOver = true
    case .tasks: onTasks()
    case .splitColumns: onSplit(pane.paneId, .columns)
    case .splitRows: onSplit(pane.paneId, .rows)
    case .close: onClose(pane.paneId)
    }
  }

  static func splitKey(_ paneId: String) -> String { "split:\(paneId)" }

  private func isDisabled(_ action: PaneHeaderAction) -> Bool {
    switch action {
    case .loop, .tasks: false
    case .newConversation: !client.connected || !PaneResetPolicy.isAvailable(pane)
    case .splitColumns, .splitRows:
      !client.connected || interaction?.blocksLayoutActions == true
        || client.actionsInFlight.contains(Self.splitKey(pane.paneId))
    case .close:
      !client.connected || interaction?.blocksLayoutActions == true
    }
  }

  private var statusText: String {
    guard pane.mode == .agent else {
      return pane.state.rawValue.replacingOccurrences(of: "_", with: " ")
    }
    return AgentPaneStatusPresentation.title(
      state: pane.state, needsAuthentication: pane.agent?.authMethods.isEmpty == false,
      hasSession: pane.agent?.sessionId != nil,
      switching: HarnessSwitchModel.isSwitching(client.agentPanes[pane.paneId]?.harnessSwitch))
  }

  private var recordsExperiments: Bool { [.terminal, .agent].contains(pane.mode) }

  private var actionCount: Int {
    var count = PaneHeaderControls.inlineControlCount
    #if DEBUG
      if recordsExperiments { count += 1 }
    #endif
    return count
  }

  #if DEBUG
    @ViewBuilder private var captureFeedback: some View {
      if recordsExperiments, let experiment = pane.experimentCapture {
        if experiment.on {
          Label(
            ExperimentCapturePresentation.activeLabel(for: pane.mode),
            systemImage: "record.circle.fill"
          )
          .foregroundStyle(MacTheme.danger).lineLimit(1)
          .accessibilityIdentifier("experiment-recording-\(pane.paneId)")
        } else if let failure = experiment.failure {
          Label("Capture stopped", systemImage: "exclamationmark.triangle.fill")
            .foregroundStyle(MacTheme.warning).lineLimit(1)
            .help(failure)
            .accessibilityLabel("Capture stopped: \(failure)")
        } else if let notice = capture.notice {
          Text(notice).foregroundStyle(MacTheme.secondary).lineLimit(1)
        }
      }
    }

    private var captureButton: some View {
      Button {
        capture.toggle(pane, client: client)
      } label: {
        Image(systemName: captureSymbol)
      }
      .help(captureActionTitle)
      .accessibilityLabel(captureActionTitle)
      .accessibilityIdentifier("experiment-capture-\(pane.paneId)")
      .disabled(!client.connected || capture.inFlight)
    }

    private var captureSymbol: String {
      pane.experimentCapture?.on == true ? "stop.circle" : "record.circle"
    }

    private var captureActionTitle: String {
      pane.experimentCapture?.on == true
        ? "Stop experiment recording" : "Start experiment recording"
    }
  #endif
}
