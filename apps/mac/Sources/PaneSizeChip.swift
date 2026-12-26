import SoyehtClient
import SwiftUI

/// Shown in a terminal pane's header while another device holds its size (contract 28, section 6).
struct PaneSizeChip: View {
  @Bindable var client: EngineClient
  let paneId: String

  var body: some View {
    if let chip = client.paneSizeChip(for: paneId) {
      Button {
        client.takeBackPaneSize(paneId)
      } label: {
        ViewThatFits(in: .horizontal) {
          HStack(spacing: MacTheme.Space.x4) {
            glyph(releasing: chip.releasing)
            Text(chip.title).lineLimit(1).truncationMode(.tail)
          }
          .frame(
            maxWidth: CGFloat(PaneLayoutContentMetrics.genericPaneHeaderModeChipWidth),
            alignment: .leading
          ).fixedSize()
          glyph(releasing: chip.releasing)
        }
        .font(MacTheme.ui(MacTheme.TypeScale.small, weight: .semibold))
        .foregroundStyle(MacTheme.warning).contentShape(Rectangle())
      }
      .buttonStyle(.plain).disabled(!client.connected || chip.releasing)
      .help(chip.help).accessibilityLabel(chip.accessibilityLabel)
      .accessibilityHint(chip.accessibilityHint)
      .accessibilityIdentifier("pane-header-size-\(paneId)")
    }
  }

  @ViewBuilder private func glyph(releasing: Bool) -> some View {
    if releasing {
      ProgressView().controlSize(.mini)
    } else {
      Image(systemName: "ipad.and.iphone")
    }
  }
}
