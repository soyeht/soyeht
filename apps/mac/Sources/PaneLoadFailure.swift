import SoyehtClient
import SoyehtProtocol
import SwiftUI

/// Why an editor or writing pane has no text to show, with a retry.
struct PaneLoadFailure: View {
  let title: String
  let reason: String
  let identifier: String
  let retry: () -> Void

  var body: some View {
    VStack(spacing: MacTheme.Space.x10) {
      Text(title)
        .font(MacTheme.ui(MacTheme.TypeScale.caption, weight: .semibold))
        .foregroundStyle(MacTheme.ink)
      Text(reason)
        .font(MacTheme.ui(MacTheme.TypeScale.caption))
        .foregroundStyle(MacTheme.secondary)
        .multilineTextAlignment(.center)
      Button(ClientPolicy.retry, action: retry)
        .buttonStyle(.paneSecondary)
        .accessibilityIdentifier(identifier)
    }
  }
}
