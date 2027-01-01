import SoyehtClient
import SwiftUI

/// The permission mode of an agent pane, in its header: the harness's own name for the mode, a
/// shield, and `warning` when the mode approves every action without asking. It opens the same
/// menu as the composer's chip (`AgentPermissionModeItems`), so the mode is one click away
/// without scrolling to the composer.
struct PaneModeChip: View {
  @Bindable var client: EngineClient
  let paneId: String

  var body: some View {
    if let modes = client.permissionModes(paneId: paneId),
      let chip = SafeDefaultsPresentation.permissionChip(modes)
    {
      Menu {
        AgentPermissionModeItems(modes: modes, warning: MacTheme.warning) {
          client.setPermissionMode(paneId, to: $0)
        }
      } label: {
        HStack(spacing: MacTheme.Space.x4) {
          if chip.applying {
            ProgressView().controlSize(.mini)
          } else {
            Image(systemName: chip.fullAccess ? "exclamationmark.shield" : "shield")
          }
          Text(chip.title).lineLimit(1).truncationMode(.tail)
        }
        .font(MacTheme.ui(MacTheme.TypeScale.small, weight: .semibold))
        .foregroundStyle(chip.fullAccess ? MacTheme.warning : MacTheme.secondary)
        .frame(
          maxWidth: CGFloat(PaneLayoutContentMetrics.genericPaneHeaderModeChipWidth),
          alignment: .leading)
      }
      .menuStyle(.borderlessButton).menuIndicator(.hidden).fixedSize()
      .disabled(!client.canConfigureAgent(paneId) || chip.applying)
      .help(chip.help)
      .accessibilityLabel("Permission mode")
      .accessibilityValue(chip.title)
      .accessibilityIdentifier("pane-header-mode-\(paneId)")
    }
  }

  /// Whether the header of `paneId` has the chip, so its layout reserves the room.
  static func isShown(client: EngineClient, paneId: String) -> Bool {
    client.permissionModes(paneId: paneId).flatMap(SafeDefaultsPresentation.permissionChip) != nil
  }
}
