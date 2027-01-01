import SoyehtProtocol
import SwiftUI

/// "Race this prompt": the person picks the installed harnesses that will each take the prompt in
/// a worktree of their own, side by side (contract 30). Flat, in the palette's roles.
struct HarnessRaceSheet: View {
  @Bindable var client: EngineClient
  let workspaceId: String
  let prompt: String
  let style: AgentConversationStyle
  var heightLimit: Double? = nil
  /// Told once the race has started, so the composer can clear what it sent.
  let started: () -> Void
  @Environment(\.dismiss) private var dismiss
  @State private var chosen: Set<String> = []
  @State private var starting = false

  private var candidates: [HarnessInfo] { HarnessRace.candidates(client.harnesses) }
  private var selected: [HarnessInfo] { HarnessRace.selected(chosen, among: candidates) }
  private var canStart: Bool {
    !starting && HarnessRace.canStart(prompt: prompt, selected: selected.count)
  }

  var body: some View {
    let pad = PaneInteriorMetrics.cardPadding
    ScrollingSheet(
      heightLimit: heightLimit, spacing: PaneInteriorMetrics.stackSpacing,
      insets: EdgeInsets(top: pad, leading: pad, bottom: pad, trailing: pad)
    ) {
      Text("Race this prompt").font(style.headingFont).foregroundStyle(style.ink)
    } fields: {
      Text(HarnessRace.label(for: prompt))
        .font(style.monoSmallFont).foregroundStyle(style.secondary).lineLimit(1)
      Text(
        "Pick \(ClientPolicy.raceMinHarnesses) to \(ClientPolicy.raceMaxHarnesses) harnesses. "
          + "Each works on it side by side in its own worktree, and you keep the one you like."
      )
      .font(style.captionFont).foregroundStyle(style.secondary)
      .fixedSize(horizontal: false, vertical: true)
      if candidates.count < ClientPolicy.raceMinHarnesses {
        Text("Fewer than \(ClientPolicy.raceMinHarnesses) harnesses are installed and ready.")
          .font(style.bodyFont).foregroundStyle(style.warning)
      }
      VStack(spacing: PaneInteriorMetrics.tightSpacing) {
        ForEach(candidates, id: \.id) { harness in row(harness) }
      }
    } footer: {
      HStack(spacing: PaneInteriorMetrics.rowSpacing) {
        Spacer()
        Button("Cancel") { if !starting { dismiss() } }
          .buttonStyle(PanePillButtonStyle(.secondary, style: style))
          .disabled(starting)
        Button("Start race") { start() }
          .buttonStyle(PanePillButtonStyle(.primary, style: style))
          .disabled(!canStart).keyboardShortcut(.defaultAction)
          .accessibilityIdentifier("harness-race-start")
      }
    }
    .frame(minWidth: DesignTokens.Layout.raceSheetMinWidth)
    .background(style.face)
    .interactiveDismissDisabled(starting)
    .closesOnEscape { if !starting { dismiss() } }
  }

  private func row(_ harness: HarnessInfo) -> some View {
    let isChosen = chosen.contains(harness.id)
    let full = !isChosen && selected.count >= ClientPolicy.raceMaxHarnesses
    let disabled = starting || full
    return Button {
      Self.toggle(harness.id, in: &chosen, among: candidates)
    } label: {
      HStack(spacing: PaneInteriorMetrics.rowSpacing) {
        Image(systemName: isChosen ? "checkmark.circle.fill" : "circle")
          .foregroundStyle(isChosen ? style.accent : style.secondary)
        Text(harness.name).font(style.bodyFont).foregroundStyle(style.ink)
        Spacer()
      }
      .padding(.horizontal, PaneInteriorMetrics.cardPadding)
      .padding(.vertical, PaneInteriorMetrics.rowVerticalPadding)
      .frame(maxWidth: .infinity, alignment: .leading)
      .background(style.canvas, in: RoundedRectangle(cornerRadius: PaneInteriorMetrics.wellRadius))
      .contentShape(Rectangle())
    }
    .buttonStyle(.plain).disabled(disabled)
    .opacity(disabled ? PaneInteriorMetrics.disabledOpacity : 1)
    .accessibilityAddTraits(isChosen ? .isSelected : [])
    .accessibilityIdentifier("harness-race-\(harness.id)")
  }

  /// One that is no longer ready is forgotten, so that its return cannot exceed the limit.
  nonisolated static func toggle(
    _ id: String, in chosen: inout Set<String>, among candidates: [HarnessInfo]
  ) {
    chosen.formIntersection(candidates.map(\.id))
    if chosen.contains(id) {
      chosen.remove(id)
    } else if chosen.count < ClientPolicy.raceMaxHarnesses {
      chosen.insert(id)
    }
  }

  private func start() {
    starting = true
    let chosenHarnesses = selected
    Task { @MainActor in
      let result = await client.startRace(
        workspaceId: workspaceId, prompt: prompt, harnesses: chosenHarnesses)
      if let failures = result.failureText { client.problem = failures }
      if !result.paneIds.isEmpty { started() }
      dismiss()
    }
  }
}
