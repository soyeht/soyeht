import SoyehtClient
import SoyehtProtocol
import SwiftUI

/// "Trust this folder?": asked the first time an undecided workspace is the one on screen. When
/// the engine does not record the answer, the sheet says so instead. Dismissing it puts the
/// question off until the app starts over (`ProjectTrustReplica`).
struct PhoneProjectTrustSheet: View {
  let client: EngineClient
  let selectedWorkspaceId: String?
  @State private var answering = false

  var body: some View {
    VStack(alignment: .leading, spacing: DesignTokens.Space.x16) {
      Text(ProjectTrustPresentation.title).font(.headline)
      // Read here, so the sheet on screen redraws when the answer's outcome replaces the question.
      switch client.projectTrustSheet(selected: selectedWorkspaceId) {
      case .question(let workspaceId):
        folder(workspaceId)
        question(workspaceId)
      case .notRecorded(let notice):
        folder(notice.workspaceId)
        failure(notice)
      case nil: EmptyView()
      }
    }
    .frame(maxWidth: .infinity, alignment: .leading)
    .padding(DesignTokens.Space.x18)
    .presentationDetents([.medium])
    .tint(PhonePalette.accent)
  }

  @ViewBuilder private func folder(_ workspaceId: String) -> some View {
    if let path = client.workspaces.first(where: { $0.workspaceId == workspaceId })?.path {
      Text(path).font(.footnote.monospaced()).foregroundStyle(PhonePalette.secondary)
        .lineLimit(2).truncationMode(.middle)
    }
  }

  @ViewBuilder private func question(_ workspaceId: String) -> some View {
    Text(ProjectTrustPresentation.summary).font(.subheadline)
      .foregroundStyle(PhonePalette.secondary)
    ForEach(ProjectTrustPresentation.choices, id: \.choice) { choice in
      if choice.isDefault {
        Button(choice.label) { answer(choice.choice, of: workspaceId) }
          .buttonStyle(.borderedProminent)
          .disabled(answering)
          .accessibilityIdentifier("project-trust-restricted")
      } else {
        Button(choice.label) { answer(choice.choice, of: workspaceId) }
          .buttonStyle(.bordered)
          .disabled(answering)
          .accessibilityIdentifier("project-trust-trusted")
      }
    }
  }

  @ViewBuilder private func failure(_ notice: ProjectTrustNotice) -> some View {
    Text(notice.message).font(.subheadline)
      .fixedSize(horizontal: false, vertical: true)
      .accessibilityIdentifier("project-trust-failure")
    if let reason = notice.reason {
      Text(reason).font(.footnote).foregroundStyle(PhonePalette.secondary)
        .fixedSize(horizontal: false, vertical: true)
    }
    Button(ClientPolicy.ok, action: close)
      .buttonStyle(.borderedProminent)
      .accessibilityIdentifier("project-trust-close")
  }

  private func close() {
    client.closeProjectTrustSheet(selected: selectedWorkspaceId)
  }

  private func answer(_ choice: ProjectTrustChoice, of workspaceId: String) {
    answering = true
    Task {
      await client.setProjectTrust(workspaceId: workspaceId, to: choice)
      answering = false
    }
  }
}

extension View {
  /// Asks "Trust this folder?" about the workspace on screen while its trust is undecided.
  func projectTrustSheet(client: EngineClient) -> some View {
    let selected = client.selectedPane?.workspaceId
    return sheet(isPresented: client.projectTrustPrompt(selected: selected)) {
      PhoneProjectTrustSheet(client: client, selectedWorkspaceId: selected)
    }
  }
}
