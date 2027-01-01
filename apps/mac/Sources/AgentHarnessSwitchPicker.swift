import AppKit
import SoyehtClient
import SoyehtProtocol
import SwiftUI

struct AgentHarnessSwitchPicker: View {
  @Bindable var client: EngineClient
  let pane: Pane
  @Binding var isPresented: Bool
  /// Held by the chip: the request outlives the popover, which Escape and a click outside close.
  let submission: HarnessSwitchSubmission
  @Binding var asked: AgentAccountItem?
  @State private var harness = ""
  @State private var model = ""
  @State private var effort = ""

  private var currentHarness: String { pane.agent?.harness ?? "" }
  private var selectedHarness: HarnessInfo? { client.harness(id: harness) }
  private var catalogue: AgentCatalogue? { client.agentCatalogues[harness] }
  private var effortOption: ConfigOption? { client.effortOption(harness: harness) }
  private var canConfirm: Bool {
    selectedHarness?.available == true && submission.requested == nil
      && client.canSwitchAgentHarness(pane.paneId)
  }
  private var validatedOptions: (model: String?, effort: String?) {
    HarnessSwitchModel.validatedOptions(
      model: model, effort: effort, catalogue: catalogue, effortOption: effortOption)
  }

  var body: some View {
    VStack(alignment: .leading, spacing: MacTheme.Space.x12) {
      VStack(alignment: .leading, spacing: MacTheme.Space.x4) {
        Text(HarnessSwitchModel.title)
          .font(MacTheme.ui(MacTheme.TypeScale.body, weight: .semibold))
        Text(HarnessSwitchModel.handoverExplanation)
          .font(MacTheme.ui(MacTheme.TypeScale.caption))
          .foregroundStyle(MacTheme.muted)
          .fixedSize(horizontal: false, vertical: true)
      }
      .padding(.horizontal, MacTheme.Space.x14)
      .padding(.top, MacTheme.Space.x14)
      AgentHarnessPicker(
        client: client, harness: $harness, model: $model, effort: $effort,
        catalogue: catalogue, effortOption: effortOption, excludingHarness: currentHarness,
        width: DesignTokens.Layout.switchPopoverWidth, height: nil)
      if let refusal = submission.refusal {
        Label(refusal, systemImage: "exclamationmark.triangle")
          .font(MacTheme.ui(MacTheme.TypeScale.caption))
          .foregroundStyle(MacTheme.warning)
          .fixedSize(horizontal: false, vertical: true)
          .padding(.horizontal, MacTheme.Space.x14)
          .accessibilityIdentifier("switch-harness-refusal")
      }
      Button(action: switchHarness) {
        Text(actionLabel)
          .font(MacTheme.ui(MacTheme.TypeScale.caption, weight: .semibold))
          .frame(maxWidth: .infinity)
      }
      .buttonStyle(.floatingPrimary)
      .disabled(!canConfirm)
      .padding(.horizontal, MacTheme.Space.x14)
      .padding(.bottom, MacTheme.Space.x14)
      AgentAccountSection(client: client, pane: pane) { item in
        guard PopoverPress.mayEnd(NSApp.currentEvent) else { return }
        asked = client.chooseAccountItem(item, paneId: pane.paneId)
        isPresented = false
      }
    }
    .frame(width: DesignTokens.Layout.switchPopoverWidth)
    .background(MacTheme.face)
    .onAppear {
      submission.clearRefusal()
      client.refreshHarnesses(rescan: false)
      selectFirstHarness()
    }
    .onChange(of: HarnessPickerModel.availabilityKeys(client.harnesses)) { _, _ in
      selectFirstHarness()
    }
    .onChange(of: harness) { _, value in
      submission.clearRefusal()
      model = ""
      effort = ""
      if selectedHarness?.available == true { client.refreshCatalogue(harness: value) }
    }
    .onChange(of: catalogue?.models.map(\.id)) { _, _ in
      if validatedOptions.model == nil { model = "" }
    }
    .onChange(of: effortOption?.options.map(\.value)) { _, _ in
      if validatedOptions.effort == nil { effort = "" }
    }
  }

  private var actionLabel: String { HarnessSwitchModel.actionLabel(for: selectedHarness) }

  private func selectFirstHarness() {
    guard selectedHarness?.available != true,
      let first = HarnessSwitchModel.defaultTarget(
        in: client.harnesses, current: currentHarness,
        preferredId: client.preferredHarnessId)
    else { return }
    harness = first.id
  }

  private func switchHarness() {
    guard canConfirm, let target = selectedHarness,
      PopoverPress.mayEnd(NSApp.currentEvent)
    else { return }
    let chosen = validatedOptions
    Task { @MainActor in
      let outcome = await submission.submit(target) {
        await client.requestAgentHarnessSwitch(
          pane.paneId, to: target, model: chosen.model, effort: chosen.effort)
      }
      // The popover shows why the engine did not take the request; closed, the app does. A
      // switch that started is told by the pane, and the popover closed with its start.
      switch outcome {
      case .switched: isPresented = false
      case .failed(let message) where !isPresented: client.problem = message
      case .failed, .unavailable, .shownInPane, nil: break
      }
    }
  }
}

/// The account of a signed-in agent pane, under the harness switch.
private struct AgentAccountSection: View {
  @Bindable var client: EngineClient
  let pane: Pane
  let choose: (AgentAccountItem) -> Void

  var body: some View {
    if let actions = AgentAccountActions(
      agent: pane.agent, paneState: pane.state, connected: client.connected)
    {
      AgentAccountPanel(actions: actions, style: MacTheme.agentConversation, run: choose)
    }
  }
}
