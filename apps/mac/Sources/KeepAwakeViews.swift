import SoyehtClient
import SoyehtProtocol
import SwiftUI

/// The keep-awake switch in the top bar, at the right of the window (contract 27): a flat plate
/// that reads on only while the system is held, and a popover with the switch, the battery floor
/// and what the engine says. The rules and every sentence are `KeepAwakePresentation`.
struct KeepAwakeButton: View {
  @Bindable var client: EngineClient
  @State private var presented = false

  var body: some View {
    let shown = client.power.presentation(connected: client.connected)
    Button {
      presented.toggle()
    } label: {
      TopBarGlyph(name: shown.symbol)
        .foregroundStyle(shown.tone.color)
    }
    .disabled(shown.mode == .unavailable)
    .help("\(shown.title). \(shown.summary)")
    .accessibilityLabel(shown.title)
    .accessibilityValue(shown.summary)
    .accessibilityIdentifier("keep-awake")
    .popover(isPresented: $presented, arrowEdge: .bottom) {
      KeepAwakePanel(client: client)
        .padding(MacTheme.Space.x12)
        .frame(width: DesignTokens.Menu.maxWidth, alignment: .leading)
    }
  }
}

/// The switch, its status line and the battery floor: the body of the popover and of the section
/// of Preferences, so the two show the same two settings.
struct KeepAwakePanel: View {
  @Bindable var client: EngineClient

  var body: some View {
    let shown = client.power.presentation(connected: client.connected)
    VStack(alignment: .leading, spacing: MacTheme.Space.x12) {
      Toggle(
        isOn: Binding(
          get: { shown.isAsked },
          set: { wish in Task { await client.power.setKeepAwake(wish, through: client) } })
      ) {
        VStack(alignment: .leading, spacing: MacTheme.Space.x2) {
          Text(shown.title)
            .font(MacTheme.chrome(MacTheme.TypeScale.caption, weight: .semibold))
          Text(shown.help)
            .font(MacTheme.chrome(MacTheme.TypeScale.control))
            .foregroundStyle(MacTheme.secondary)
            .fixedSize(horizontal: false, vertical: true)
        }
      }
      .toggleStyle(.switch)
      .tint(MacTheme.accent)
      .disabled(!shown.canChange)
      .accessibilityIdentifier("keep-awake-switch")
      notes(shown)
      floor(shown)
    }
    .frame(maxWidth: .infinity, alignment: .leading)
  }

  @ViewBuilder private func notes(_ shown: KeepAwakePresentation) -> some View {
    if let line = shown.statusLine {
      note(line, tone: shown.tone, identifier: "keep-awake-status")
    }
    if let line = shown.lidNote {
      note(line, tone: .quiet, identifier: "keep-awake-lid-note")
    }
    if let line = shown.batteryNote {
      note(line, tone: .quiet, identifier: "keep-awake-battery-note")
    }
    if let approval = shown.approval {
      VStack(alignment: .leading, spacing: MacTheme.Space.x8) {
        note(approval.text, tone: shown.tone, identifier: "keep-awake-approval-text")
        Button(approval.buttonTitle) { client.power.requestHelperApproval() }
          .buttonStyle(.paneSecondary)
          .accessibilityIdentifier("keep-awake-approve")
      }
    }
  }

  private func note(_ text: String, tone: KeepAwakePresentation.Tone, identifier: String)
    -> some View
  {
    Text(text)
      .font(MacTheme.chrome(MacTheme.TypeScale.control))
      .foregroundStyle(tone == .warning ? MacTheme.warning : MacTheme.secondary)
      .fixedSize(horizontal: false, vertical: true)
      .accessibilityIdentifier(identifier)
  }

  private func floor(_ shown: KeepAwakePresentation) -> some View {
    HStack(spacing: MacTheme.Space.x8) {
      Text(shown.floorTitle)
        .font(MacTheme.chrome(MacTheme.TypeScale.control, weight: .semibold))
        .foregroundStyle(MacTheme.secondary)
        .fixedSize(horizontal: false, vertical: true)
      Spacer(minLength: MacTheme.Space.x8)
      Picker(
        shown.floorTitle,
        selection: Binding(
          get: { client.power.batteryFloorPercent },
          set: { percent in Task { await client.power.setBatteryFloor(percent, through: client) } })
      ) {
        ForEach(shown.floorChoices, id: \.percent) { choice in
          Text(choice.title).tag(choice.percent)
        }
      }
      .labelsHidden()
      .pickerStyle(.menu)
      .fixedSize()
      .disabled(!shown.canChooseFloor)
      .accessibilityIdentifier("keep-awake-floor")
    }
  }
}

extension KeepAwakePresentation.Tone {
  /// The palette role the plate is drawn in.
  @MainActor var color: Color {
    switch self {
    case .quiet: MacTheme.secondary
    case .active: MacTheme.accent
    case .warning: MacTheme.warning
    }
  }
}
