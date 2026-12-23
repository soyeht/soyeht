import SoyehtProtocol
import SwiftUI

/// A line under the header with a reason and a button: a conflict to compare, or a save that
/// failed and can be tried again, or edits the engine refused. Closing the tab is the tab bar's.
struct EditorBanner: View {
  let text: String
  let actionTitle: String
  var actionHelp = ""
  /// A second thing the person can do, before `actionTitle`.
  var retry: (() -> Void)?
  let action: () -> Void

  var body: some View {
    HStack(spacing: MacTheme.Space.x8) {
      Image(systemName: "exclamationmark.triangle.fill")
        .font(.system(size: MacTheme.TypeScale.control, weight: .semibold)).foregroundStyle(
          MacTheme.danger)
      Text(text)
        .font(MacTheme.ui(MacTheme.TypeScale.caption, weight: .semibold))
        .foregroundStyle(MacTheme.ink).lineLimit(2).help(text)
      Spacer(minLength: 0)
      if let retry {
        Button(ClientPolicy.tryAgain, action: retry)
          .font(MacTheme.ui(MacTheme.TypeScale.small, weight: .bold))
          .buttonStyle(.paneSecondary)
      }
      Button(actionTitle, action: action)
        .font(MacTheme.ui(MacTheme.TypeScale.small, weight: .bold))
        .buttonStyle(.paneSecondary).help(actionHelp)
    }
    .padding(.horizontal, MacTheme.Space.x10).frame(minHeight: 34)
    .paneWell(radius: MacTheme.Radius.compact)
  }
}
