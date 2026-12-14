import SoyehtClient
import SoyehtProtocol
import SwiftUI

/// The chip a header shows while a message between agents is on screen: `→ Builder` on the pane
/// that wrote it, `← Planner` on the pane that received it. The sender's chip is a quiet `well`
/// pill with an `accent` word; the recipient's is the `accent` pill, so the eye lands there.
struct AgentMessageFlowChip: View {
  let flow: AgentMessageFlow

  var body: some View {
    let received = flow.direction == .received
    Text(flow.text)
      .font(MacTheme.ui(MacTheme.TypeScale.small, weight: .semibold))
      .foregroundStyle(received ? MacTheme.onAccent : MacTheme.accent)
      .lineLimit(1).truncationMode(.tail)
      .padding(.horizontal, MacTheme.Space.x6).padding(.vertical, MacTheme.Space.x1)
      .background(received ? MacTheme.accent : MacTheme.well, in: Capsule())
      .accessibilityElement(children: .ignore)
      .accessibilityLabel(flow.accessibilityLabel)
      .accessibilityIdentifier("agent-message-flow-\(flow.direction.rawValue)")
  }
}

/// The header chip of one pane. It reads this pane's cell of the store alone, so a message
/// redraws the two headers it is about and no other of the 60 on the screen.
struct AgentMessageFlowHeaderChip: View {
  let flows: AgentMessageFlowStore
  let paneId: String
  @Environment(\.accessibilityReduceMotion) private var reduceMotion

  var body: some View {
    let flow = flows.flow(for: paneId)
    ZStack {
      if let flow {
        AgentMessageFlowChip(flow: flow)
          .transition(reduceMotion ? .identity : .opacity)
      }
    }
    .animation(reduceMotion ? nil : .easeOut(duration: 0.2), value: flow)
  }
}

/// A rim of `accent` around the pane that received a message, over the card and under the person's
/// hands: it takes no hit and no focus, and the pane stays flat inside.
struct AgentMessageFlowGlow: View {
  let flows: AgentMessageFlowStore
  let paneId: String
  @Environment(\.accessibilityReduceMotion) private var reduceMotion

  var body: some View {
    let lit = flows.flow(for: paneId)?.direction == .received
    RoundedRectangle(cornerRadius: PaneShellMetrics.cornerRadius, style: .continuous)
      .strokeBorder(MacTheme.accent, lineWidth: PaneShellMetrics.flowRimWidth)
      .opacity(lit ? 1 : 0)
      .animation(reduceMotion ? nil : .easeOut(duration: 0.3), value: lit)
      .allowsHitTesting(false)
      .accessibilityHidden(true)
  }
}
