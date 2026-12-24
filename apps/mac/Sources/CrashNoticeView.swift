import SoyehtClient
import SoyehtProtocol
import SwiftUI

/// The quiet notice "Soyeht closed unexpectedly" (ADR 0127, contract 16): what happened, that
/// nothing was sent, "Copy report" (which is Copy diagnostics, since the report is part of it)
/// and "Dismiss". The desktop app shows the same sentences.
struct CrashNoticeView: View {
  @Environment(CrashNotice.self) private var notice
  @Environment(DiagnosticsCopy.self) private var diagnostics

  var body: some View {
    VStack(alignment: .leading, spacing: MacTheme.Space.x8) {
      Text(ClientPolicy.crashNoticeTitle)
        .font(MacTheme.ui(MacTheme.TypeScale.body, weight: .semibold))
      Text(ClientPolicy.crashNoticeSummary)
        .font(MacTheme.ui(MacTheme.TypeScale.caption))
        .foregroundStyle(MacTheme.secondary)
      DiagnosticsMessage(identifier: "crash-notice")
      HStack(spacing: MacTheme.Space.x10) {
        Spacer()
        Button(ClientPolicy.crashNoticeDismiss) { Task { await notice.dismiss() } }
          .buttonStyle(.floatingSecondary)
          .accessibilityIdentifier("crash-notice-dismiss")
        Button(ClientPolicy.crashNoticeCopy) {
          Task { await notice.copyReport(using: diagnostics) }
        }
        .buttonStyle(.floatingPrimary)
        .disabled(diagnostics.phase == .working)
        .accessibilityIdentifier("crash-notice-copy")
      }
    }
    .padding(MacTheme.Space.x18)
    .frame(maxWidth: .infinity)
    .floatingSurface(.menu)
    .macCover(.crashNotice)
    .accessibilityElement(children: .contain)
    .accessibilityIdentifier("crash-notice")
  }
}
