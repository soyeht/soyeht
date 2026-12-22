import SoyehtClient
import SoyehtProtocol
import SwiftUI

/// "Uninstall Soyeht?": what goes and what stays, and the two ways to do it (ADR 0118). Keeping
/// the data is the primary answer; neither is bound to Return.
struct UninstallSheet: View {
  let uninstall: AppUninstall

  var body: some View {
    VStack(alignment: .leading, spacing: MacTheme.Space.x18) {
      Text(ClientPolicy.uninstallTitle)
        .font(MacTheme.ui(MacTheme.TypeScale.heading, weight: .semibold))
      sentence(ClientPolicy.uninstallSummary)
      sentence(ClientPolicy.uninstallKeepSummary)
      sentence(ClientPolicy.uninstallDeleteSummary + " " + ClientPolicy.uninstallDeleteMacNote)
      sentence(ClientPolicy.uninstallMacAppNote)
      if let message = uninstall.message {
        Text(message)
          .font(MacTheme.ui(MacTheme.TypeScale.control, weight: .semibold))
      }
      HStack(spacing: MacTheme.Space.x10) {
        Button(ClientPolicy.cancel) { uninstall.cancel() }
          .buttonStyle(.floatingSecondary)
          .keyboardShortcut(.cancelAction)
        Spacer()
        Button(ClientPolicy.uninstallDelete) { answer(deletingData: true) }
          .buttonStyle(.floatingDanger)
        Button(ClientPolicy.uninstallKeep) { answer(deletingData: false) }
          .buttonStyle(.floatingPrimary)
      }
      .disabled(uninstall.phase == .working)
    }
    .padding(MacTheme.Space.x18)
    .macSheetSurface(.uninstall)
    .accessibilityElement(children: .contain)
    .accessibilityIdentifier("uninstall-sheet")
  }

  private func sentence(_ text: String) -> some View {
    Text(text)
      .font(MacTheme.ui(MacTheme.TypeScale.control))
      .foregroundStyle(MacTheme.secondary)
      .fixedSize(horizontal: false, vertical: true)
  }

  private func answer(deletingData: Bool) {
    Task { await uninstall.uninstall(deletingData: deletingData) }
  }
}

private struct UninstallSheetHost: ViewModifier {
  let uninstall: AppUninstall

  func body(content: Content) -> some View {
    content.sheet(
      isPresented: Binding(
        get: { uninstall.isPresented }, set: { if !$0 { uninstall.cancel() } })
    ) {
      UninstallSheet(uninstall: uninstall)
    }
  }
}

extension View {
  /// The sheet of "Uninstall Soyeht…", which the app menu opens.
  func uninstallSheet(_ uninstall: AppUninstall) -> some View {
    modifier(UninstallSheetHost(uninstall: uninstall))
  }
}
