import SoyehtClient
import SoyehtProtocol
import SwiftUI

/// "Trust this folder?": the question the first time an undecided workspace becomes the active
/// one, and again when the person opens it from the editor's restricted marker. When the engine
/// does not record the answer, the sheet says so instead. Dismissing it puts the question off
/// until the app starts over (`ProjectTrustReplica`).
struct ProjectTrustSheet: View, ProjectTrustLook {
  let client: EngineClient
  let selectedWorkspaceId: String?

  var body: some View {
    VStack(alignment: .leading, spacing: MacTheme.Space.x18) {
      Text(ProjectTrustPresentation.title)
        .font(MacTheme.ui(MacTheme.TypeScale.heading, weight: .semibold))
      ProjectTrustSheetFlow(client: client, selectedWorkspaceId: selectedWorkspaceId, look: self)
    }
    .padding(MacTheme.Space.x18)
    .macSheetSurface(.projectTrust)
    // Escape closes without answering. It needs a button of its own: the visible ones answer,
    // and a button takes one keyboard shortcut.
    .background {
      Button(ClientPolicy.cancel) {
        client.closeProjectTrustSheet(selected: selectedWorkspaceId)
      }
      .keyboardShortcut(.cancelAction)
      .frame(width: 0, height: 0)
      .opacity(0)
      .focusable(false)
      .accessibilityHidden(true)
    }
    .accessibilityElement(children: .contain)
    .accessibilityIdentifier("project-trust-sheet")
  }

  func folder(_ path: Text) -> some View {
    path.font(MacTheme.mono(MacTheme.TypeScale.small)).foregroundStyle(MacTheme.secondary)
  }

  @ViewBuilder func question(_ asking: ProjectTrustAsking) -> some View {
    Text(ProjectTrustPresentation.summary)
      .font(MacTheme.ui(MacTheme.TypeScale.control))
      .foregroundStyle(MacTheme.secondary)
    HStack(spacing: MacTheme.Space.x10) {
      Spacer()
      ForEach(ProjectTrustPresentation.choices, id: \.choice) { choice in
        if choice.isDefault {
          Button(choice.label) { asking.answer(choice.choice) }
            .buttonStyle(.floatingPrimary)
            .keyboardShortcut(.defaultAction)
            .disabled(asking.answering)
        } else {
          Button(choice.label) { asking.answer(choice.choice) }
            .buttonStyle(.floatingSecondary)
            .disabled(asking.answering)
        }
      }
    }
  }

  @ViewBuilder func failure(_ failed: ProjectTrustFailed) -> some View {
    Text(failed.notice.message)
      .font(MacTheme.ui(MacTheme.TypeScale.control))
      .fixedSize(horizontal: false, vertical: true)
      .accessibilityIdentifier("project-trust-failure")
    if let reason = failed.notice.reason {
      Text(reason)
        .font(MacTheme.ui(MacTheme.TypeScale.small))
        .foregroundStyle(MacTheme.secondary)
        .fixedSize(horizontal: false, vertical: true)
    }
    HStack {
      Spacer()
      Button(ClientPolicy.ok) { failed.close() }
        .buttonStyle(.floatingPrimary)
        .keyboardShortcut(.defaultAction)
        .accessibilityIdentifier("project-trust-close")
    }
  }
}

private struct ProjectTrustSheetHost: ViewModifier {
  @Bindable var client: EngineClient
  let selectedWorkspaceId: String?

  func body(content: Content) -> some View {
    content.appSheet(isPresented: client.projectTrustPrompt(selected: selectedWorkspaceId)) {
      ProjectTrustSheet(client: client, selectedWorkspaceId: selectedWorkspaceId)
    }
  }
}

extension View {
  /// Asks "Trust this folder?" about the workspace on screen while its trust is undecided.
  func projectTrustSheet(client: EngineClient, selectedWorkspaceId: String?) -> some View {
    modifier(ProjectTrustSheetHost(client: client, selectedWorkspaceId: selectedWorkspaceId))
  }
}
