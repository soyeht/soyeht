#if os(macOS)
  import SoyehtProtocol
  import SoyehtTheme
  import SwiftUI

  /// "Uninstall Soyeht?": what goes and what stays, and the two ways to do it (ADR 0118). Keeping
  /// the data is the primary answer; neither is bound to Return. The project folders go only when
  /// the person ticks them.
  public struct UninstallSheetView: View {
    let uninstall: AppUninstall
    let openSessions: Int
    let leaving: @MainActor () async -> Void

    public init(
      uninstall: AppUninstall, openSessions: Int = 0,
      leaving: @escaping @MainActor () async -> Void = {}
    ) {
      self.uninstall = uninstall
      self.openSessions = openSessions
      self.leaving = leaving
    }

    public var body: some View {
      let colors = SoyehtThemeColors.active
      VStack(alignment: .leading, spacing: DesignTokens.Space.x18) {
        Text(ClientPolicy.uninstallTitle)
          .font(PaneInteriorFont.ui(DesignTokens.TypeScale.heading, weight: .semibold))
          .foregroundStyle(colors.ink)
        sentence(ClientPolicy.uninstallSummary)
        if openSessions > 0 {
          sentence("\(ClientPolicy.uninstallSessionsCount) \(String(openSessions))")
        }
        sentence(ClientPolicy.uninstallKeepSummary)
        sentence(
          ClientPolicy.uninstallDeleteSummary + " " + ClientPolicy.uninstallDeleteMacNote)
        if let projects = uninstall.projects {
          choice(projects)
        }
        sentence(ClientPolicy.uninstallMacOldModelsNote)
        sentence(ClientPolicy.uninstallMacAppNote)
        if let message = uninstall.message {
          Text(message)
            .font(PaneInteriorFont.ui(DesignTokens.TypeScale.control, weight: .semibold))
            .foregroundStyle(colors.ink)
        }
        HStack(spacing: DesignTokens.Space.x10) {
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
      .task { await uninstall.listProjects() }
    }

    @ViewBuilder private func choice(_ projects: ProjectFolders) -> some View {
      let colors = SoyehtThemeColors.active
      VStack(alignment: .leading, spacing: DesignTokens.Space.x8) {
        sentence(ClientPolicy.uninstallProjectsKept)
        Text(verbatim: projects.path)
          .font(PaneInteriorFont.ui(DesignTokens.TypeScale.control))
          .foregroundStyle(colors.ink)
          .textSelection(.enabled)
          .fixedSize(horizontal: false, vertical: true)
        sentence("\(ClientPolicy.uninstallProjectsCount) \(String(projects.folders))")
        Button {
          uninstall.toggleProjects()
        } label: {
          HStack(spacing: DesignTokens.Space.x8) {
            Image(systemName: uninstall.deletesProjects ? "checkmark.square" : "square")
            Text(ClientPolicy.uninstallDeleteProjects)
              .font(PaneInteriorFont.ui(DesignTokens.TypeScale.control, weight: .semibold))
          }
          .foregroundStyle(colors.ink)
          .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .disabled(uninstall.phase == .working)
        .accessibilityAddTraits(uninstall.deletesProjects ? .isSelected : [])
        .accessibilityIdentifier("uninstall-projects")
        if uninstall.deletesProjects {
          Text(ClientPolicy.uninstallDeleteProjectsNote)
            .font(PaneInteriorFont.ui(DesignTokens.TypeScale.control))
            .foregroundStyle(colors.danger)
            .fixedSize(horizontal: false, vertical: true)
        }
      }
    }

    private func sentence(_ text: String) -> some View {
      Text(text)
        .font(PaneInteriorFont.ui(DesignTokens.TypeScale.control))
        .foregroundStyle(SoyehtThemeColors.active.secondary)
        .fixedSize(horizontal: false, vertical: true)
    }

    private func answer(deletingData: Bool) {
      Task { await uninstall.uninstall(deletingData: deletingData, leaving: leaving) }
    }
  }
#endif
