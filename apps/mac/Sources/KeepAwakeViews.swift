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
    .accessibilityAddTraits(shown.isOn ? .isSelected : [])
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
    .foregroundStyle(MacTheme.ink)
    .frame(maxWidth: .infinity, alignment: .leading)
  }

  @ViewBuilder private func notes(_ shown: KeepAwakePresentation) -> some View {
    if let line = shown.statusLine {
      note(line, tone: shown.tone, identifier: "keep-awake-status")
    }
    if let line = shown.releaseLine {
      note(line, tone: .quiet, identifier: "keep-awake-release")
    }
    if let line = shown.lidNote {
      note(line, tone: .quiet, identifier: "keep-awake-lid-note")
    }
    if let line = shown.batteryNote {
      note(line, tone: .quiet, identifier: "keep-awake-battery-note")
    }
    if let approval = shown.approval {
      VStack(alignment: .leading, spacing: MacTheme.Space.x8) {
        note(approval.text, tone: .quiet, identifier: "keep-awake-approval-text")
        Button(approval.buttonTitle) { client.power.requestHelperApproval() }
          .buttonStyle(.panePrimary)
          .accessibilityIdentifier("keep-awake-approve")
      }
    }
  }

  /// A line under the switch. A warning is read in `ink` behind a dot of the warning role: the
  /// role alone is too faint to read on every palette.
  private func note(_ text: String, tone: KeepAwakePresentation.Tone, identifier: String)
    -> some View
  {
    HStack(alignment: .firstTextBaseline, spacing: MacTheme.Space.x8) {
      if tone == .warning {
        Circle().fill(MacTheme.warning).frame(width: MacTheme.Space.x8, height: MacTheme.Space.x8)
      }
      Text(text)
        .font(
          MacTheme.chrome(
            MacTheme.TypeScale.control, weight: tone == .warning ? .semibold : .regular)
        )
        .foregroundStyle(tone == .warning ? MacTheme.ink : MacTheme.secondary)
        .fixedSize(horizontal: false, vertical: true)
    }
    .accessibilityElement(children: .combine)
    .accessibilityIdentifier(identifier)
  }

  /// The select of design C: a label above a 32 high field on `canvas` with a hairline; its menu
  /// is the system's, with a check on the chosen floor.
  private func floor(_ shown: KeepAwakePresentation) -> some View {
    VStack(alignment: .leading, spacing: MacTheme.Space.x6) {
      Text(shown.floorTitle)
        .font(MacTheme.chrome(MacTheme.TypeScale.control, weight: .semibold))
        .foregroundStyle(MacTheme.secondary)
        .fixedSize(horizontal: false, vertical: true)
      Menu {
        ForEach(shown.floorChoices, id: \.percent) { choice in
          Button {
            Task { await client.power.setBatteryFloor(choice.percent, through: client) }
          } label: {
            if choice.isSelected {
              Label(choice.title, systemImage: "checkmark")
            } else {
              Text(choice.title)
            }
          }
        }
      } label: {
        HStack(spacing: MacTheme.Space.x8) {
          Text(shown.floorChoices.first(where: \.isSelected)?.title ?? "")
            .font(MacTheme.chrome(MacTheme.TypeScale.caption, weight: .semibold))
          Spacer(minLength: MacTheme.Space.x8)
          Image(systemName: "chevron.up.chevron.down")
            .font(.system(size: DesignTokens.Glyph.chevron, weight: .semibold))
            .foregroundStyle(MacTheme.muted)
        }
        .padding(.horizontal, MacTheme.Space.x10)
        .frame(maxWidth: .infinity)
        .frame(height: DesignTokens.Control.height)
        .background(
          MacTheme.canvas, in: RoundedRectangle(cornerRadius: DesignTokens.Control.radius)
        )
        .overlay(
          RoundedRectangle(cornerRadius: DesignTokens.Control.radius)
            .stroke(MacTheme.well, lineWidth: MacTheme.Space.x1)
        )
        .contentShape(Rectangle())
      }
      .menuStyle(.button)
      .menuIndicator(.hidden)
      .buttonStyle(.plain)
      .disabled(!shown.canChooseFloor)
      .opacity(shown.canChooseFloor ? 1 : DesignTokens.PaneInterior.disabledOpacity)
      .accessibilityLabel(shown.floorTitle)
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
