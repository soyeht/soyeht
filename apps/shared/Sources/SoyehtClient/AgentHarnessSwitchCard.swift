import SoyehtProtocol
import SwiftUI

/// The pane's line about a switch of agent, above the composer: the other agent is starting, with
/// the working spinner, or the switch failed, with the engine's reason until the person has read it.
struct AgentHarnessSwitchCard: View {
  let status: HarnessSwitchStatus
  let style: AgentConversationStyle
  let dismiss: () -> Void

  var body: some View {
    VStack(alignment: .leading, spacing: PaneInteriorMetrics.compactSpacing) {
      HStack(spacing: PaneInteriorMetrics.compactSpacing) {
        if status.kind == .starting {
          ProgressView().controlSize(.small).tint(style.accent)
        } else {
          Image(systemName: "exclamationmark.triangle").foregroundStyle(style.warning)
        }
        Text(status.title).font(style.headingFont)
          .foregroundStyle(status.kind == .starting ? style.ink : style.warning)
          .fixedSize(horizontal: false, vertical: true)
      }
      if let detail = status.detail {
        Text(detail).font(style.captionFont).foregroundStyle(style.secondary)
          .fixedSize(horizontal: false, vertical: true)
          .textSelection(.enabled)
      }
      if status.kind == .failed {
        HStack {
          Spacer()
          Button(ClientPolicy.ok, action: dismiss)
            .buttonStyle(PanePillButtonStyle(.secondary, style: style))
        }
      }
    }
    .frame(maxWidth: .infinity, alignment: .leading)
    .padding(PaneInteriorMetrics.cardPadding)
    .paneInteriorFill(style.canvas)
    .accessibilityIdentifier("agent-harness-switch-\(status.kind.rawValue)")
  }
}
