import SoyehtClient
import SoyehtProtocol
import SwiftUI

struct PaneAutomationPanel: View {
  @Bindable var client: EngineClient
  let pane: Pane
  let dismiss: () -> Void
  @State private var role = AgentPaneRole.worker
  @State private var prompt = LoopPresentation.defaultPrompt
  @State private var interval = LoopPresentation.defaultInterval
  @State private var maxRounds = LoopPresentation.defaultMaxRounds
  @State private var stopWhen = LoopPresentation.defaultStopWhen
  @State private var enabled = false
  @State private var applying = false
  @State private var isOpen = false

  var body: some View {
    VStack(alignment: .leading, spacing: MacTheme.Space.x12) {
      header
      sectionLabel(LoopPresentation.promptHeading)
      promptEditor
      sectionLabel(LoopPresentation.whenHeading)
      idleTrigger
      loopOptions
      rules
      footer
    }
    .padding(EdgeInsets(top: 14, leading: 16, bottom: 16, trailing: 16))
    .frame(width: DesignTokens.Layout.loopPanelWidth).foregroundStyle(MacTheme.ink)
    .floatingSurface(.menu)
    .onAppear {
      isOpen = true
      load()
    }
    .onDisappear { isOpen = false }
  }

  private var header: some View {
    HStack(spacing: MacTheme.Space.x8) {
      Menu {
        Button(LoopPresentation.workerRole) { role = .worker }
        Button(LoopPresentation.leadRole) { role = .chief }
      } label: {
        HStack(spacing: MacTheme.Space.x8) {
          Image(systemName: PaneHeaderAction.loop.systemImage).font(
            .system(size: 15, weight: .medium)
          )
          .foregroundStyle(MacTheme.accent)
          Text(LoopPresentation.title)
            .font(MacTheme.ui(14, weight: .semibold)).foregroundStyle(MacTheme.ink)
        }
      }
      .menuIndicator(.hidden).buttonStyle(.plain)
      .help("Pane role: \(role == .chief ? "lead" : "worker")")
      Spacer()
      Button {
        enabled.toggle()
      } label: {
        PreferenceToggle(isOn: enabled)
      }
      .buttonStyle(.plain).accessibilityLabel("Run a task loop")
      .accessibilityValue(enabled ? "On" : "Off")
    }
  }

  private var promptEditor: some View {
    TextEditor(text: $prompt).font(MacTheme.ui(MacTheme.TypeScale.caption, weight: .medium))
      .lineSpacing(4).scrollContentBackground(.hidden).floatingField(textArea: true)
      .frame(height: 88).keepsHostPathsOut(of: $prompt, for: client)
  }

  private var idleTrigger: some View {
    HStack(spacing: MacTheme.Space.x2) {
      Text(LoopPresentation.everyInterval).foregroundStyle(MacTheme.muted)
        .frame(maxWidth: .infinity).padding(.vertical, MacTheme.Space.x6)
      Text(LoopPresentation.whenIdle).foregroundStyle(MacTheme.ink)
        .frame(maxWidth: .infinity).padding(.vertical, MacTheme.Space.x6)
        .background(
          MacTheme.hover, in: RoundedRectangle(cornerRadius: DesignTokens.Menu.rowRadius))
    }
    .font(MacTheme.ui(MacTheme.TypeScale.control, weight: .semibold))
    .padding(MacTheme.Space.x3).background(MacTheme.well, in: Capsule())
    .accessibilityElement(children: .ignore)
    .accessibilityLabel(LoopPresentation.idleExplanation)
  }

  private var loopOptions: some View {
    HStack(spacing: MacTheme.Space.x8) {
      Menu {
        ForEach(LoopPresentation.intervalChoices, id: \.self) { value in
          Button(LoopPresentation.intervalLabel(value)) { interval = value }
        }
      } label: {
        optionLabel(icon: "timer", text: LoopPresentation.intervalLabel(interval))
      }
      Menu {
        ForEach(LoopPresentation.roundChoices, id: \.self) { value in
          Button(LoopPresentation.roundLabel(value)) { maxRounds = value }
        }
      } label: {
        optionLabel(icon: "number", text: LoopPresentation.roundLabel(maxRounds))
      }
      Menu {
        ForEach(LoopPresentation.stopChoices, id: \.self) { value in
          Button(LoopPresentation.stopChoiceTitle(value)) { stopWhen = value }
        }
      } label: {
        optionLabel(icon: "calendar", text: LoopPresentation.stopLabel(stopWhen))
      }
    }
    .menuIndicator(.hidden).buttonStyle(.plain).fixedSize(horizontal: false, vertical: true)
  }

  private var rules: some View {
    VStack(alignment: .leading, spacing: MacTheme.Space.x5) {
      ForEach(LoopPresentation.rules, id: \.self) { rule($0) }
    }.padding(EdgeInsets(top: 4, leading: 2, bottom: 0, trailing: 2))
  }

  private var footer: some View {
    HStack(spacing: MacTheme.Space.x8) {
      Text(loopStatus)
        .font(MacTheme.mono(MacTheme.TypeScale.small, weight: .medium))
        .foregroundStyle(MacTheme.muted).lineLimit(1)
      Spacer(minLength: 0)
      Button(LoopPresentation.cancelTitle, action: dismiss).buttonStyle(.plain)
      Button(LoopPresentation.applyTitle, action: apply).buttonStyle(.plain)
        .disabled(applying || !LoopPresentation.canApply(enabled: enabled, prompt: prompt))
    }
    .font(MacTheme.ui(MacTheme.TypeScale.control, weight: .semibold))
    .foregroundStyle(MacTheme.accent).padding(.top, MacTheme.Space.x6)
  }

  private func sectionLabel(_ value: String) -> some View {
    Text(value).pickerHeading()
  }

  private func optionLabel(icon: String, text: String) -> some View {
    HStack(spacing: MacTheme.Space.x5) {
      Image(systemName: icon).font(.system(size: 12, weight: .medium))
      Text(text).font(MacTheme.ui(MacTheme.TypeScale.control, weight: .semibold))
      Image(systemName: "chevron.down").font(.system(size: 11, weight: .medium))
        .foregroundStyle(MacTheme.muted)
    }
    .foregroundStyle(MacTheme.secondary).floatingField()
  }

  private func rule(_ value: String) -> some View {
    HStack(alignment: .top, spacing: MacTheme.Space.x6) {
      Image(systemName: "checkmark").font(.system(size: 12, weight: .medium))
        .foregroundStyle(MacTheme.success)
      Text(value).font(MacTheme.ui(MacTheme.TypeScale.control, weight: .medium))
        .foregroundStyle(MacTheme.secondary)
    }
  }

  private func load() {
    role = pane.agent?.role ?? .worker
    let start = LoopPresentation.initial(client.paneLoops[pane.paneId])
    (prompt, interval, maxRounds, stopWhen, enabled) = start
  }

  private func apply() {
    applying = true
    if role != pane.agent?.role { client.setPaneRole(pane.paneId, role: role) }
    Task {
      let accepted = await client.setLoop(
        paneId: pane.paneId, prompt: prompt, interval: interval, maxRounds: maxRounds,
        stopWhen: stopWhen, enabled: enabled)
      applying = false
      // Closed meanwhile, it would close the panel opened since.
      if accepted, isOpen { dismiss() }
    }
  }

  private var loopStatus: String {
    LoopPresentation.status(
      enabled: enabled, paneName: pane.name, rounds: client.paneLoops[pane.paneId]?.rounds ?? 0)
  }
}
