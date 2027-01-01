import SoyehtClient
import SoyehtProtocol
import SwiftUI

/// "Trust this folder?": asked the first time an undecided workspace is the one on screen. When
/// the engine does not record the answer, the sheet says so instead. Dismissing it puts the
/// question off until the app starts over (`ProjectTrustReplica`).
struct PhoneProjectTrustSheet: View, ProjectTrustLook {
  let client: EngineClient
  let selectedWorkspaceId: String?

  var body: some View {
    GeometryReader { proxy in
      ScrollView {
        VStack(alignment: .leading, spacing: DesignTokens.Space.x16) {
          Text(ProjectTrustPresentation.title).font(.headline)
          ProjectTrustSheetFlow(
            client: client, selectedWorkspaceId: selectedWorkspaceId, look: self)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(DesignTokens.Space.x18)
        .frame(minHeight: proxy.size.height)
      }
      .scrollBounceBehavior(.basedOnSize)
    }
    .presentationDetents([.medium, .large])
    .tint(PhonePalette.accent)
  }

  func folder(_ path: Text) -> some View {
    path.font(.footnote.monospaced()).foregroundStyle(PhonePalette.secondary)
  }

  @ViewBuilder func question(_ asking: ProjectTrustAsking) -> some View {
    Text(ProjectTrustPresentation.summary).font(.subheadline)
      .foregroundStyle(PhonePalette.secondary)
    ForEach(ProjectTrustPresentation.choices, id: \.choice) { choice in
      if choice.isProminent {
        Button(choice.label) { asking.answer(choice.choice) }
          .buttonStyle(.borderedProminent)
          .disabled(asking.answering)
          .accessibilityIdentifier("project-trust-restricted")
      } else {
        Button(choice.label) { asking.answer(choice.choice) }
          .buttonStyle(.bordered)
          .disabled(asking.answering)
          .accessibilityIdentifier("project-trust-trusted")
      }
    }
  }

  @ViewBuilder func failure(_ failed: ProjectTrustFailed) -> some View {
    Text(failed.notice.message).font(.subheadline)
      .fixedSize(horizontal: false, vertical: true)
      .accessibilityIdentifier("project-trust-failure")
    if let reason = failed.notice.reason {
      Text(reason).font(.footnote).foregroundStyle(PhonePalette.secondary)
        .fixedSize(horizontal: false, vertical: true)
    }
    Button(ClientPolicy.ok) { failed.close() }
      .buttonStyle(.borderedProminent)
      .accessibilityIdentifier("project-trust-close")
  }
}

extension View {
  /// Asks "Trust this folder?" about the workspace on screen while its trust is undecided.
  func projectTrustSheet(client: EngineClient, selectedWorkspaceId: String?) -> some View {
    sheet(isPresented: client.projectTrustPrompt(selected: selectedWorkspaceId)) {
      PhoneProjectTrustSheet(client: client, selectedWorkspaceId: selectedWorkspaceId)
    }
    .onChange(of: selectedWorkspaceId) { left, _ in
      if let left { client.projectTrust.leave(left) }
    }
  }
}
