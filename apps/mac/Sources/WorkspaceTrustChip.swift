import SoyehtClient
import SwiftUI

/// Whether the folder of the workspace on screen is trusted, in the top bar: "Restricted" while
/// nobody trusted it (an undecided folder runs as a restricted one), "Trusted" after the person
/// did. It opens the "Trust this folder?" sheet again, where the answer can be changed.
struct WorkspaceTrustChip: View {
  @Bindable var client: EngineClient
  let workspaceId: String?
  /// False in a narrow window (`TopBarLayoutPolicy`): the glyph alone, which its help and its
  /// accessibility label put in words.
  var showsLabel = true

  var body: some View {
    if let workspaceId,
      let chip = SafeDefaultsPresentation.trustChip(client.projectTrust.trust(for: workspaceId))
    {
      Button {
        client.projectTrust.requestReview(workspaceId)
      } label: {
        HStack(spacing: MacTheme.Space.x4) {
          Image(systemName: chip.restricted ? "lock.shield" : "checkmark.shield")
          if showsLabel { Text(chip.label) }
        }
        .font(MacTheme.chrome(MacTheme.TypeScale.caption, weight: .semibold))
        .foregroundStyle(MacTheme.secondary)
        .fixedSize()
        .frame(
          minWidth: showsLabel ? nil : MacPaneLayoutMetrics.topBarControlHeight,
          minHeight: showsLabel ? nil : MacPaneLayoutMetrics.topBarControlHeight
        )
        .contentShape(Rectangle())
      }
      .buttonStyle(.plain)
      .disabled(!client.connected)
      .paletteFocusRing(Capsule())
      .help(chip.help)
      .accessibilityLabel(chip.help)
      .accessibilityValue(chip.label)
      .accessibilityIdentifier("workspace-trust-chip")
    }
  }
}
