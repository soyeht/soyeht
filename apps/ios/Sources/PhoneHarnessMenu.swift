import SoyehtClient
import SoyehtProtocol
import SwiftUI

/// The composer's harness chip on the iPhone and iPad, after "+". Like the Mac composer
/// it names the harness the pane runs ("Claude ▾") and restarts the pane on another
/// one; the engine hands the conversation over to the new session.
struct PhoneHarnessMenu: View {
  let client: EngineClient
  let paneId: String
  @State private var target: HarnessInfo?
  /// The request on its way, and why the engine did not take the last one.
  @State private var submission = HarnessSwitchSubmission()
  /// The account switch the person chose, asked about with the note a menu would cut short.
  @State private var accountSwitch: AgentAccountItem?
  @State private var asked: AgentAccountItem?

  private var current: String? { client.pane(paneId)?.agent?.harness }
  private var switchState: AgentHarnessSwitchView? { client.agentPanes[paneId]?.harnessSwitch }

  var body: some View {
    if let current {
      let targetPresented = Binding(get: { target != nil }, set: { if !$0 { target = nil } })
      let switchPresented = Binding(
        get: { accountSwitch != nil }, set: { if !$0 { accountSwitch = nil } })
      Menu {
        menuContent(current: current)
      } label: {
        label(current: current)
      }
      .menuStyle(.button)
      .buttonStyle(.plain)
      .menuIndicator(.hidden)
      .disabled(!client.canSwitchAgentHarness(paneId) || submission.requested != nil)
      .accessibilityLabel(HarnessSwitchControl.accessibilityLabel)
      .accessibilityValue(control(current: current).title)
      .accessibilityHint(HarnessSwitchControl.accessibilityHint)
      .accessibilityIdentifier("agent-harness-menu")
      .task(id: client.connected) {
        if client.connected { client.refreshHarnesses() }
      }
      .confirmationDialog(
        HarnessSwitchModel.actionLabel(for: target) + "?",
        isPresented: targetPresented,
        titleVisibility: .visible, presenting: target
      ) { item in
        Button(HarnessSwitchModel.actionLabel(for: item)) { switchHarness(to: item) }
          .accessibilityIdentifier("agent-harness-confirm")
        Button("Cancel", role: .cancel) {}
      } message: { _ in
        Text(HarnessSwitchModel.handoverExplanation)
      }
      .closesWhenItsSubjectChanges(client: client, paneId: paneId, isPresented: targetPresented)
      .confirmationDialog(
        AgentAccountActions.switchTitle + "?",
        isPresented: switchPresented,
        titleVisibility: .visible, presenting: accountSwitch
      ) { item in
        Button(item.title) { client.run(item, paneId: paneId) }
          .accessibilityIdentifier(item.accessibilityIdentifier)
        Button("Cancel", role: .cancel) {}
      } message: { _ in
        Text(AgentAccountActions.explanation)
      }
      .closesWhenItsSubjectChanges(client: client, paneId: paneId, isPresented: switchPresented)
      .asksBeforeSigningOut($asked, client: client, paneId: paneId)
      .alert(
        "Could not switch agent",
        isPresented: Binding(
          get: { submission.refusal != nil }, set: { if !$0 { submission.clearRefusal() } })
      ) {
        Button(ClientPolicy.ok) { submission.clearRefusal() }
      } message: {
        Text(submission.refusal ?? "")
      }
    }
  }

  /// A menu cuts a long line, so the handover is explained where the choice is confirmed.
  @ViewBuilder private func menuContent(current: String) -> some View {
    let layout = HarnessSwitchModel.layout(client.harnesses, current: current)
    if layout.isEmpty {
      if client.harnessListStalled {
        Text(BackgroundLoad.harnesses.failureText)
        Button {
          client.refreshHarnesses()
        } label: {
          Label("Try again", systemImage: "arrow.clockwise")
        }
      } else {
        Text(client.harnessesLoading ? "Loading agents…" : "No other agents")
      }
    }
    ForEach(layout.sections, id: \.group) { section in
      Section(section.group.title) {
        ForEach(section.items, id: \.id, content: harnessButton)
      }
    }
    if !layout.more.isEmpty {
      Menu(HarnessPickerLayout.moreTitle) {
        ForEach(layout.more, id: \.id, content: harnessButton)
      }
      .accessibilityIdentifier("agent-harness-more")
    }
    Divider()
    Button {
      client.refreshHarnesses(rescan: true)
    } label: {
      Label("Check agents again", systemImage: "arrow.clockwise")
    }
    if let pane = client.pane(paneId),
      let actions = AgentAccountActions(
        agent: pane.agent, paneState: pane.state, connected: client.connected)
    {
      accountSection(actions)
    }
  }

  /// The shared account items in a native menu; the Mac shows the same items in a popover. A menu
  /// cuts a long line, so the note on switching is read where the switch is confirmed. The sign-in
  /// itself finishes in the browser on the Mac.
  @ViewBuilder private func accountSection(_ actions: AgentAccountActions) -> some View {
    Section(AgentAccountActions.sectionTitle) {
      ForEach(actions.items) { item in
        Button(role: item.isDestructive ? .destructive : nil) {
          if item.question != nil { asked = item } else { accountSwitch = item }
        } label: {
          Label(item.title, systemImage: item.systemImage)
        }
        .disabled(!actions.isEnabled)
        .accessibilityIdentifier(item.accessibilityIdentifier)
      }
    }
  }

  private func harnessButton(_ item: HarnessInfo) -> some View {
    Button {
      target = item
    } label: {
      Text(item.name)
      Text(HarnessPickerModel.statusLabel(for: item))
    }
    .disabled(!item.available)
    .accessibilityIdentifier("agent-harness-\(item.id)")
  }

  /// The composer's harness chip: logo, name and chevron, as on the Mac.
  private func label(current: String) -> some View {
    AgentHarnessChipLabel(
      control: control(current: current), harnessId: current, style: .standard)
  }

  /// The running harness, or the one the pane is switching to.
  private func control(current: String) -> HarnessSwitchControl {
    HarnessSwitchModel.control(
      current: current, switchState: switchState, requested: submission.requested,
      harnesses: client.harnesses, paneName: client.pane(paneId)?.name)
  }

  private func switchHarness(to item: HarnessInfo) {
    target = nil
    guard client.canSwitchAgentHarness(paneId, to: item.id) else { return }
    Task {
      await submission.submit(item) {
        await client.requestAgentHarnessSwitch(paneId, to: item)
      }
    }
  }
}
