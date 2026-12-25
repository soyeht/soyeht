import SoyehtClient
import SwiftUI

/// "Keep this one", on the header of each pane of a harness race (contract 30): an `accent` pill
/// that asks before it closes the other panes.
struct RaceKeepButton: View {
  let action: () -> Void

  var body: some View {
    Button(action: action) {
      Text("Keep this one")
        .font(MacTheme.ui(MacTheme.TypeScale.small, weight: .semibold))
        .foregroundStyle(MacTheme.onAccent)
        .lineLimit(1).fixedSize(horizontal: true, vertical: false)
        .padding(.horizontal, MacTheme.Space.x6).padding(.vertical, MacTheme.Space.x1)
        .background(MacTheme.accent, in: Capsule())
        .contentShape(Capsule())
    }
    .buttonStyle(.plain)
    .help("Keep this pane and close the other panes of the race")
    .accessibilityIdentifier("race-keep")
  }
}

extension View {
  /// The question "Keep this one" asks, which names what happens to the other panes.
  func raceKeepConfirmation(
    isPresented: Binding<Bool>, plan: HarnessRace.KeepPlan?, keep: @escaping () -> Void
  ) -> some View {
    questionSheet(
      isPresented.wrappedValue ? plan.map(QuestionPresentation.keepingRace) : nil
    ) { answer in
      isPresented.wrappedValue = false
      if answer == .confirm { keep() }
    }
    // A race that ends from elsewhere takes its question with it, for good.
    .onChange(of: plan == nil) { _, gone in
      if gone { isPresented.wrappedValue = false }
    }
  }
}
